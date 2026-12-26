//! Step 30 (the integration engine): the four widgets rewritten as data give
//! exactly what their Rust gave, word for word, on recorded answers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use bottleship::integrations::{built_in, lines_from};
use serde_json::Value;

fn recorded(name: &str) -> Value {
    let path = format!(
        "{}/tests/data/integrations/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// An integration from the plugin library (step 45g), read as a plugin's
/// file is (uploaded files' rules), or else a built-in one.
fn integration(key: &str) -> bottleship::integrations::Integration {
    let path = format!(
        "{}/library/{key}/integrations/{key}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read(&path) {
        Ok(bytes) => bottleship::integrations::read(&bytes).unwrap(),
        Err(_) => built_in(key).unwrap(),
    }
}

fn engine(key: &str, answer: &Value, now: i64) -> Vec<bottleship::widgets::Line> {
    let integration = integration(key);
    let mut lines = Vec::new();
    for read in &integration.reads {
        lines.extend(lines_from(&integration, read, answer, now).unwrap());
    }
    // The Rust it is compared with had no links (added after); they are
    // tested on their own below.
    for line in &mut lines {
        line.link = None;
    }
    lines
}

fn engine_with_links(key: &str, answer: &Value, now: i64) -> Vec<bottleship::widgets::Line> {
    let integration = integration(key);
    let mut lines = Vec::new();
    for read in &integration.reads {
        lines.extend(lines_from(&integration, read, answer, now).unwrap());
    }
    lines
}

#[test]
fn radarr_and_sonarr_lines_lead_to_their_own_pages() {
    let films: Value = serde_json::from_str(
        r#"[{"title":"Alien","titleSlug":"alien-1979","inCinemas":"2026-12-02T00:00:00Z"},
            {"title":"No slug","inCinemas":"2026-12-03T00:00:00Z"}]"#,
    )
    .unwrap();
    let lines = engine_with_links("radarr", &films, RECORDED_AT);
    assert_eq!(lines[0].link.as_deref(), Some("/movie/alien-1979"));
    assert_eq!(lines[1].link, None);
    // A slug that tries to climb out is not a link.
    let odd: Value = serde_json::from_str(
        r#"[{"title":"Bad","titleSlug":"../admin","inCinemas":"2026-12-02T00:00:00Z"}]"#,
    )
    .unwrap();
    assert_eq!(engine_with_links("radarr", &odd, RECORDED_AT)[0].link, None);
}

/// 2026-11-18 07:00 UTC, when the answers were recorded.
const RECORDED_AT: i64 = 1_794_985_200;

#[test]
fn sonarr_as_data_matches_its_rust() {
    let answer = recorded("sonarr.json");
    let rust = before::sonarr_lines(&answer);
    assert!(rust.len() >= 5);
    assert_eq!(engine("sonarr", &answer, RECORDED_AT), rust);
    // Odd answers too: no title, "TBA", no numbers, a series with no title.
    let odd: Value = serde_json::from_str(
        r#"[{"airDateUtc":"2026-12-01T01:00:00Z","series":{"title":"A"},"title":"TBA","seasonNumber":1,"episodeNumber":2},
            {"airDateUtc":"2026-11-30T01:00:00Z","series":{"title":"B"},"title":""},
            {"airDateUtc":"2026-11-29T01:00:00Z","series":{"title":""},"title":"x"},
            {"airDateUtc":"not a date","series":{"title":"C"}},
            {"series":{"title":"D"}},
            {"airDateUtc":"2026-11-28T01:00:00Z","title":"no series"}]"#,
    )
    .unwrap();
    assert_eq!(
        engine("sonarr", &odd, RECORDED_AT),
        before::sonarr_lines(&odd)
    );
    assert_eq!(
        engine("sonarr", &Value::Null, RECORDED_AT),
        before::sonarr_lines(&Value::Null)
    );
}

#[test]
fn radarr_as_data_matches_its_rust() {
    let answer = recorded("radarr.json");
    for now in [RECORDED_AT, 1_780_000_000, 1_800_000_000, 1_900_000_000] {
        assert_eq!(
            engine("radarr", &answer, now),
            before::radarr_lines(&answer, now),
            "{now}"
        );
    }
    let odd: Value = serde_json::from_str(
        r#"[{"title":"Only disc","physicalRelease":"2026-12-02T00:00:00Z"},
            {"title":"All past","inCinemas":"2020-01-01T00:00:00Z"},
            {"title":"Just now","inCinemas":"2026-11-18T06:30:00Z"},
            {"inCinemas":"2026-12-02T00:00:00Z"},
            {"title":"","digitalRelease":"2026-12-03T00:00:00Z"}]"#,
    )
    .unwrap();
    assert_eq!(
        engine("radarr", &odd, RECORDED_AT),
        before::radarr_lines(&odd, RECORDED_AT)
    );
}

#[test]
fn jellyfin_as_data_matches_its_rust() {
    // Trimmed from real answers on 2026-11-13 (nothing was playing when
    // this step's answers were recorded).
    let sessions: Value = serde_json::from_str(
        r#"[{"UserName":"owner","Client":"Bottleship test player","DeviceName":"Living room TV",
             "PlayState":{"PositionTicks":150000000,"IsPaused":false},
             "NowPlayingItem":{"Name":"Test Pattern (2026)","Type":"Movie","RunTimeTicks":600230000}},
            {"UserName":"robin","DeviceName":"Phone",
             "PlayState":{"PositionTicks":0,"IsPaused":true},
             "NowPlayingItem":{"Name":"Dream Scenari-Moe","SeriesName":"The Simpsons",
                               "ParentIndexNumber":38,"IndexNumber":7}},
            {"UserName":"","DeviceName":"Tablet","PlayState":{"PositionTicks":999},
             "NowPlayingItem":{"Name":"","SeriesName":"Show","RunTimeTicks":0}},
            {"UserName":"idle","DeviceName":"Laptop","PlayState":{}}]"#,
    )
    .unwrap();
    let rust = before::jellyfin_lines(&sessions);
    assert_eq!(rust.len(), 3);
    // The table's cells came later (widget faces, part 3); the rest matches.
    let lines: Vec<_> = engine("jellyfin", &sessions, RECORDED_AT)
        .into_iter()
        .map(|mut line| {
            // And the copy for everyone but admins (#396).
            line.shared = None;
            line.with_cells(Vec::new())
        })
        .collect();
    assert_eq!(lines, rust);
    assert_eq!(
        engine("jellyfin", &Value::Null, RECORDED_AT),
        before::jellyfin_lines(&Value::Null)
    );
}

#[test]
fn pihole_as_data_matches_its_rust() {
    let answer = recorded("pihole.json");
    assert_eq!(
        engine("pihole", &answer, RECORDED_AT),
        before::pihole_lines(&answer).unwrap()
    );
    let odd: Value =
        serde_json::from_str(r#"{"queries":{"total":1234567,"blocked":0,"percent_blocked":-3}}"#)
            .unwrap();
    assert_eq!(
        engine("pihole", &odd, RECORDED_AT),
        before::pihole_lines(&odd).unwrap()
    );
    // Missing counts: both say the answer can't be read.
    let broken: Value = serde_json::from_str(r#"{"queries":{"total":5}}"#).unwrap();
    assert!(before::pihole_lines(&broken).is_none());
    let integration = built_in("pihole").unwrap();
    assert!(lines_from(&integration, &integration.reads[0], &broken, RECORDED_AT).is_err());
}

/// The four widgets' Rust as it was before step 30 (moved here from
/// `src/widgets/apps.rs` when the engine replaced it, with its English words
/// written out), kept only as the reference the data files must match.
mod before {
    use bottleship::widgets::Line;
    use jiff::Timestamp;
    use serde_json::Value;

    // The original's own number grouping, not the engine's.
    fn grouped(number: i64) -> String {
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

    /// `2026-11-16T01:00:00Z` (or with fractions of a second) as seconds.
    fn moment(text: &str) -> Option<i64> {
        text.parse::<Timestamp>().ok().map(Timestamp::as_second)
    }

    fn text(value: Option<&Value>) -> &str {
        value.and_then(Value::as_str).unwrap_or("")
    }

    /// One line per session that is playing something: the title (with its
    /// series), then who, on what, how far in, and whether it's paused.
    pub(super) fn jellyfin_lines(sessions: &Value) -> Vec<Line> {
        sessions
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|session| {
                let item = session.get("NowPlayingItem")?;
                let name = text(item.get("Name"));
                let main = match item.get("SeriesName").and_then(Value::as_str) {
                    Some(series) if !series.is_empty() => {
                        match (
                            item.get("ParentIndexNumber").and_then(Value::as_i64),
                            item.get("IndexNumber").and_then(Value::as_i64),
                        ) {
                            (Some(season), Some(episode)) => {
                                format!("{series} S{season:02}E{episode:02}: {name}")
                            }
                            _ => format!("{series}: {name}"),
                        }
                    }
                    _ => name.to_string(),
                };
                let mut details: Vec<String> = Vec::new();
                for field in ["UserName", "DeviceName"] {
                    let value = text(session.get(field));
                    if !value.is_empty() {
                        details.push(value.to_string());
                    }
                }
                let position = session
                    .pointer("/PlayState/PositionTicks")
                    .and_then(Value::as_f64);
                let length = item.get("RunTimeTicks").and_then(Value::as_f64);
                if let (Some(position), Some(length)) = (position, length)
                    && length > 0.0
                {
                    let percent = (position / length * 100.0).clamp(0.0, 100.0).round() as u64;
                    details.push(format!("{percent}%"));
                }
                if session
                    .pointer("/PlayState/IsPaused")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    details.push("Paused".to_string());
                }
                Some(Line::new(&main, &details.join(" · "), None))
            })
            .collect()
    }

    /// How much was blocked (of how many queries), and how big the blocklist is.
    pub(super) fn pihole_lines(summary: &Value) -> Option<Vec<Line>> {
        let count = |pointer: &str| -> Option<u64> {
            summary
                .pointer(pointer)
                .and_then(Value::as_f64)
                .filter(|number| *number >= 0.0)
                .map(|number| number.round() as u64)
        };
        let blocked = count("/queries/blocked")?;
        let total = count("/queries/total")?;
        let percent = summary
            .pointer("/queries/percent_blocked")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let tenths = (percent * 10.0).round().clamp(0.0, 1000.0) as u64;
        let mut lines = vec![Line::new(
            &format!("{} blocked", grouped(blocked as i64)),
            &format!(
                "{}.{}% of {} queries in the last 24 hours",
                tenths / 10,
                tenths % 10,
                grouped(total as i64)
            ),
            None,
        )];
        if let Some(domains) = count("/gravity/domains_being_blocked") {
            lines.push(Line::new(
                &format!("{} domains on the blocklist", grouped(domains as i64)),
                "",
                None,
            ));
        }
        Some(lines)
    }

    /// One line per episode, soonest first: the series, then `S38E07` and the
    /// episode's title, at its air time.
    pub(super) fn sonarr_lines(episodes: &Value) -> Vec<Line> {
        let mut lines: Vec<Line> = episodes
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|episode| {
                let at = moment(episode.get("airDateUtc")?.as_str()?)?;
                let series = episode.pointer("/series/title").and_then(Value::as_str)?;
                let mut sub = match (
                    episode.get("seasonNumber").and_then(Value::as_i64),
                    episode.get("episodeNumber").and_then(Value::as_i64),
                ) {
                    (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
                    _ => String::new(),
                };
                let title = text(episode.get("title"));
                if !title.is_empty() && title != "TBA" {
                    if !sub.is_empty() {
                        sub.push_str(" · ");
                    }
                    sub.push_str(title);
                }
                Some(Line::new(series, &sub, Some(at)))
            })
            .collect();
        lines.sort_by_key(|line| line.at);
        lines
    }

    /// One line per film, soonest first: its title, and its next release (in
    /// cinemas, digital, or on disc) from now on.
    pub(super) fn radarr_lines(movies: &Value, now: i64) -> Vec<Line> {
        let mut lines: Vec<Line> = movies
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|movie| {
                let title = movie.get("title")?.as_str()?;
                let (at, kind) = [
                    ("inCinemas", "In cinemas"),
                    ("digitalRelease", "Digital release"),
                    ("physicalRelease", "On disc"),
                ]
                .into_iter()
                .filter_map(|(field, kind)| Some((moment(movie.get(field)?.as_str()?)?, kind)))
                .filter(|(at, _)| *at + 3600 > now)
                .min_by_key(|(at, _)| *at)?;
                Some(Line::new(title, kind, Some(at)))
            })
            .collect();
        lines.sort_by_key(|line| line.at);
        lines
    }
}

#[test]
fn numbers_bars_and_calendar_days_are_shapes_a_file_can_choose() {
    use bottleship::widgets::Look;
    let file = r#"{
      "format": 1, "key": "example", "name": "Example", "version": "1.0.0",
      "reads": [{
        "path": "/api/status", "rows": "items",
        "lines": [
          { "main": ["count"], "detail": ["label"], "look": "number", "require": ["{kind|not:disk}"] },
          { "main": ["name"], "detail": ["used"], "look": "bar",
            "bar": { "value": "{used|count}", "max": "{size|count}" }, "require": ["{kind|not:count}"] },
          { "main": ["name"], "look": "day", "moment": "at", "require": ["{at|moment}"] }
        ]
      }],
      "words": { "count": "{value|count|grouped}", "label": "{name}", "name": "{name}",
                 "used": "{used|percent_of:size}% used" }
    }"#;
    let integration = bottleship::integrations::read(file.as_bytes()).unwrap();
    let answer: Value = serde_json::from_str(
        r#"{"items":[{"kind":"count","name":"Downloads","value":1234},
                     {"kind":"disk","name":"Disk","used":40,"size":160},
                     {"kind":"event","name":"Bin day","at":"2026-11-23T07:00:00Z"}]}"#,
    )
    .unwrap();
    let lines = lines_from(&integration, &integration.reads[0], &answer, 0).unwrap();
    let looks: Vec<Look> = lines.iter().map(|line| line.look).collect();
    assert!(looks.contains(&Look::Number));
    assert!(looks.contains(&Look::Bar {
        value: 40,
        max: 160
    }));
    assert!(looks.contains(&Look::Day));
    let number = lines.iter().find(|line| line.look == Look::Number).unwrap();
    assert_eq!(
        (number.main.as_str(), number.sub.as_str()),
        ("1,234", "Downloads")
    );
    // Stored and read back, the looks stay.
    let stored = bottleship::widgets::to_stored(&lines);
    assert_eq!(bottleship::widgets::from_stored(&stored), lines);
    // A bar without its numbers is refused when the file is read.
    let mut broken: Value = serde_json::from_str(file).unwrap();
    broken["reads"][0]["lines"][1]
        .as_object_mut()
        .unwrap()
        .remove("bar");
    let broken = broken.to_string();
    assert!(bottleship::integrations::read(broken.as_bytes()).is_err());
}

// ----- step 31's starter set ----------------------------------------------------

fn texts(lines: &[bottleship::widgets::Line]) -> Vec<(String, String)> {
    lines
        .iter()
        .map(|line| (line.main.clone(), line.sub.clone()))
        .collect()
}

#[test]
fn plex_says_whats_playing() {
    // Plex's /status/sessions answer as JSON (Bottleship asks for JSON).
    let answer: Value = serde_json::from_str(
        r#"{"MediaContainer":{"size":2,"Metadata":[
            {"type":"episode","title":"Dream Scenari-Moe","grandparentTitle":"The Simpsons","parentIndex":38,"index":7,
             "viewOffset":300000,"duration":1200000,"User":{"title":"robin"},
             "Player":{"title":"Living room TV","state":"paused"}},
            {"type":"track","title":"A song","grandparentTitle":"A band","parentIndex":1,"index":7,
             "viewOffset":0,"duration":600000,"User":{"title":"kim"},"Player":{"title":"Kitchen","state":"playing"}},
            {"title":"Test Pattern (2026)","viewOffset":0,"duration":600000,
             "User":{"title":"owner"},"Player":{"title":"Phone","state":"playing"}}]}}"#,
    )
    .unwrap();
    assert_eq!(
        texts(&engine("plex", &answer, RECORDED_AT)),
        vec![
            (
                "The Simpsons S38E07: Dream Scenari-Moe".to_string(),
                "robin · Living room TV · 25% · Paused".to_string()
            ),
            ("A song".to_string(), "kim · Kitchen · 0%".to_string()),
            (
                "Test Pattern (2026)".to_string(),
                "owner · Phone · 0%".to_string()
            ),
        ]
    );
    // Nothing playing (the real answer on dev-box, 2026-11-18): no lines.
    let empty: Value = serde_json::from_str(r#"{"MediaContainer":{"size":0}}"#).unwrap();
    assert!(engine("plex", &empty, RECORDED_AT).is_empty());
}

#[test]
fn lidarr_lists_albums_coming_out() {
    let answer: Value = serde_json::from_str(
        r#"[{"title":"Later Album","releaseDate":"2026-12-20T00:00:00Z","artist":{"artistName":"B"}},
            {"title":"Soon Album","releaseDate":"2026-11-25T00:00:00Z","artist":{"artistName":"A"}},
            {"title":"No artist","releaseDate":"2026-11-30T00:00:00Z"},
            {"title":"No date"}]"#,
    )
    .unwrap();
    let lines = engine("lidarr", &answer, RECORDED_AT);
    assert_eq!(
        lines
            .iter()
            .map(|line| line.main.as_str())
            .collect::<Vec<_>>(),
        vec!["A: Soon Album", "No artist", "B: Later Album"]
    );
    assert!(lines.iter().all(|line| line.at.is_some()));
}

#[test]
fn prowlarr_counts_indexers_and_failing_ones() {
    use bottleship::widgets::Look;
    let integration = built_in("prowlarr").unwrap();
    let indexers: Value =
        serde_json::from_str(r#"[{"name":"a"},{"name":"b"},{"name":"c"}]"#).unwrap();
    let failing: Value = serde_json::from_str(r#"[{"indexerId":2}]"#).unwrap();
    let first = lines_from(&integration, &integration.reads[0], &indexers, RECORDED_AT).unwrap();
    let second = lines_from(&integration, &integration.reads[1], &failing, RECORDED_AT).unwrap();
    assert_eq!(
        texts(&first),
        vec![("3".to_string(), "Indexers".to_string())]
    );
    assert_eq!(
        texts(&second),
        vec![("1".to_string(), "Failing now".to_string())]
    );
    assert_eq!(first[0].look, Look::Number);
    // The real, empty answers on dev-box: zero of each.
    let empty: Value = serde_json::from_str("[]").unwrap();
    let zero = lines_from(&integration, &integration.reads[0], &empty, RECORDED_AT).unwrap();
    assert_eq!(
        texts(&zero),
        vec![("0".to_string(), "Indexers".to_string())]
    );
}

#[test]
fn bazarr_counts_missing_subtitles() {
    let answer = recorded("bazarr.json");
    assert_eq!(
        texts(&engine("bazarr", &answer, RECORDED_AT)),
        vec![
            ("0".to_string(), "Episodes missing subtitles".to_string()),
            ("0".to_string(), "Films missing subtitles".to_string()),
            ("0".to_string(), "Subtitle providers held back".to_string()),
        ]
    );
    let broken: Value = serde_json::from_str(r#"{"status":1}"#).unwrap();
    let integration = integration("bazarr");
    assert!(lines_from(&integration, &integration.reads[0], &broken, RECORDED_AT).is_err());
}

#[test]
fn adguard_home_counts_blocked_queries_and_says_when_protection_is_off() {
    let integration = integration("adguardhome");
    let stats = recorded("adguardhome-stats.json");
    let status = recorded("adguardhome-status.json");
    let lines = |answer: &Value, read: usize| {
        texts(&lines_from(&integration, &integration.reads[read], answer, RECORDED_AT).unwrap())
    };
    // Recorded from AdGuard Home 1.0.0 on dev-box: 6 queries, 3 blocked.
    assert_eq!(
        lines(&stats, 0),
        vec![("3 blocked".to_string(), "50% of 6 queries".to_string())]
    );
    assert_eq!(
        lines(&status, 1),
        vec![("Protection is on".to_string(), String::new())]
    );
    let off: Value = serde_json::from_str(r#"{"protection_enabled":false}"#).unwrap();
    assert_eq!(
        lines(&off, 1),
        vec![("Protection is off".to_string(), String::new())]
    );
    // No queries yet: the count, without a share.
    let quiet: Value =
        serde_json::from_str(r#"{"num_dns_queries":0,"num_blocked_filtering":0}"#).unwrap();
    assert_eq!(
        lines(&quiet, 0),
        vec![("0 blocked".to_string(), String::new())]
    );
    // Counts missing: the answer can't be read.
    let broken: Value = serde_json::from_str(r#"{"num_dns_queries":5}"#).unwrap();
    assert!(lines_from(&integration, &integration.reads[0], &broken, RECORDED_AT).is_err());
}

#[test]
fn seerr_counts_requests_by_where_they_are() {
    let integration = built_in("seerr").unwrap();
    let lines = |answer: &Value, read: usize| {
        texts(&lines_from(&integration, &integration.reads[read], answer, RECORDED_AT).unwrap())
    };
    // Recorded from Seerr 3.5.2 on dev-box: three requests, all approved,
    // none downloaded yet (no Radarr or Sonarr behind it).
    assert_eq!(
        lines(&recorded("seerr-requests.json"), 0),
        vec![
            ("0".to_string(), "Requests waiting for approval".to_string()),
            ("3".to_string(), "Approved, not here yet".to_string()),
            ("0".to_string(), "Requests ready to watch".to_string()),
        ]
    );
    assert_eq!(
        lines(&recorded("seerr-issues.json"), 1),
        vec![("0".to_string(), "Open issues".to_string())]
    );
    let busy: Value =
        serde_json::from_str(r#"{"total":1204,"pending":1203,"processing":0,"available":1}"#)
            .unwrap();
    assert_eq!(lines(&busy, 0)[0].0, "1,203");
    // No pending count: the answer can't be read.
    let broken: Value = serde_json::from_str(r#"{"total":3}"#).unwrap();
    assert!(lines_from(&integration, &integration.reads[0], &broken, RECORDED_AT).is_err());
}

// ----- form sign-in, POST reads and the session header (qBittorrent,
// Transmission) ----------------------------------------------------------------

/// What a pretend app was sent: method, path, headers (lower-case names),
/// body.
type Seen = (String, String, Vec<(String, String)>, String);

/// A pretend app on a free port: each request is recorded and answered by
/// `answer` (status line plus headers, and body).
async fn pretend_app(
    answer: impl Fn(&Seen) -> (String, String) + Send + Sync + 'static,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Seen>::new()));
    let log = seen.clone();
    let answer = std::sync::Arc::new(answer);
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let (log, answer) = (log.clone(), answer.clone());
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buffer = [0u8; 4096];
                // Head, then as much body as Content-Length says.
                loop {
                    let n = tcp.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&raw).to_string();
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let mut lines = head.lines();
                let mut first = lines.next().unwrap_or("").split(' ');
                let (method, path) = (
                    first.next().unwrap_or("").to_string(),
                    first.next().unwrap_or("").to_string(),
                );
                let headers = lines
                    .filter_map(|line| line.split_once(':'))
                    .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
                    .collect();
                let request: Seen = (method, path, headers, body.to_string());
                let (status_and_headers, reply) = answer(&request);
                log.lock().unwrap().push(request);
                let _ = tcp
                    .write_all(
                        format!(
                            "HTTP/1.1 {status_and_headers}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = tcp.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

fn target(address: &str) -> bottleship::widgets::apps::Target {
    bottleship::widgets::apps::Target {
        address: bottleship::fetch::AppAddress::parse_connection(address).unwrap(),
        trusted: None,
    }
}

fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
    seen.2
        .iter()
        .find(|(found, _)| found == name)
        .map(|(_, value)| value.as_str())
}

#[tokio::test]
async fn qbittorrent_signs_in_with_a_form_and_sends_its_cookie_back() {
    let (address, seen) = pretend_app(|request| match request.1.as_str() {
        "/api/v2/auth/login" => (
            "204 No Content\r\nSet-Cookie: QBT_SID_8090=abcDEF123456; HttpOnly; path=/".into(),
            String::new(),
        ),
        "/api/v2/auth/logout" => ("200 OK".into(), String::new()),
        "/api/v2/transfer/info"
            if header(request, "cookie") == Some("QBT_SID_8090=abcDEF123456") =>
        {
            (
                "200 OK".into(),
                r#"{"dl_info_speed":2048,"up_info_speed":0}"#.into(),
            )
        }
        _ if header(request, "cookie") == Some("QBT_SID_8090=abcDEF123456") => {
            ("200 OK".into(), r#"[{"name":"debian"}]"#.into())
        }
        _ => ("403 Forbidden".into(), String::new()),
    })
    .await;
    let integration = built_in("qbittorrent").unwrap();
    // A password with the characters a form must encode.
    let lines = bottleship::integrations::run(
        &integration,
        &target(&address),
        Some("admin:p&ss=w%rd:x y"),
        RECORDED_AT,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&lines),
        vec![
            (
                "2.0 KB/s".to_string(),
                "Download speed · Up 0 B/s".to_string()
            ),
            ("1".to_string(), "Downloading".to_string()),
            ("1".to_string(), "Seeding".to_string()),
            ("1".to_string(), "With errors".to_string()),
            ("1".to_string(), "Torrents in all".to_string()),
        ]
    );
    let seen = seen.lock().unwrap().clone();
    let login = &seen[0];
    assert_eq!(
        (login.0.as_str(), login.1.as_str()),
        ("POST", "/api/v2/auth/login")
    );
    assert_eq!(
        header(login, "content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(login.3, "username=admin&password=p%26ss%3Dw%25rd%3Ax%20y");
    let last = seen.last().unwrap();
    assert_eq!(
        (last.0.as_str(), last.1.as_str()),
        ("POST", "/api/v2/auth/logout")
    );
    assert_eq!(header(last, "cookie"), Some("QBT_SID_8090=abcDEF123456"));
}

#[tokio::test]
async fn a_form_sign_in_without_a_cookie_or_with_401_is_refused() {
    use bottleship::widgets::Problem;
    let integration = built_in("qbittorrent").unwrap();
    // Older qBittorrent: 200 "Fails." and no cookie.
    let (address, seen) = pretend_app(|_| ("200 OK".into(), "Fails.".into())).await;
    let refused =
        bottleship::integrations::run(&integration, &target(&address), Some("a:b"), 0).await;
    assert_eq!(refused, Err(Problem::Refused));
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "nothing read after a refused sign-in"
    );
    let (address, _) = pretend_app(|_| ("401 Unauthorized".into(), String::new())).await;
    let refused =
        bottleship::integrations::run(&integration, &target(&address), Some("a:b"), 0).await;
    assert_eq!(refused, Err(Problem::Refused));
    // A cookie that would break the header line is left out: refused too.
    let (address, _) = pretend_app(|_| {
        (
            "204 No Content\r\nSet-Cookie: bad name=1\r\nSet-Cookie: SID=a\"b; path=/".into(),
            String::new(),
        )
    })
    .await;
    let refused =
        bottleship::integrations::run(&integration, &target(&address), Some("a:b"), 0).await;
    assert_eq!(refused, Err(Problem::Refused));
    // No colon: an API key, sent as one and never to the sign-in page.
    let (address, seen) = pretend_app(|_| ("403 Forbidden".into(), String::new())).await;
    let refused =
        bottleship::integrations::run(&integration, &target(&address), Some("nocolon"), 0).await;
    assert_eq!(refused, Err(Problem::Refused));
    {
        let seen = seen.lock().unwrap();
        assert!(!seen.is_empty());
        for request in seen.iter() {
            assert_ne!(request.1, "/api/v2/auth/login");
            assert_eq!(header(request, "authorization"), Some("Bearer nocolon"));
        }
    }
    // An app with only this way to sign in: not a username and password.
    let only_form = built_in("freshrss").unwrap();
    let refused =
        bottleship::integrations::run(&only_form, &target(&address), Some("nocolon"), 0).await;
    assert_eq!(refused, Err(Problem::NoKey));
}

#[tokio::test]
async fn transmission_posts_and_asks_once_more_with_the_session_header() {
    let (address, seen) = pretend_app(|request| {
        if header(request, "x-transmission-session-id") == Some("sess-42") {
            (
                "200 OK".into(),
                r#"{"arguments":{"activeTorrentCount":0,"pausedTorrentCount":1,"torrentCount":1},"result":"success"}"#.into(),
            )
        } else {
            (
                "409 Conflict\r\nX-Transmission-Session-Id: sess-42".into(),
                String::new(),
            )
        }
    })
    .await;
    let integration = integration("transmission");
    let lines = bottleship::integrations::run(&integration, &target(&address), None, 0)
        .await
        .unwrap();
    assert_eq!(
        texts(&lines),
        vec![
            ("0".to_string(), "Active".to_string()),
            ("1".to_string(), "Paused".to_string()),
            ("1".to_string(), "Torrents in all".to_string()),
        ]
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(
        seen.iter()
            .all(|s| s.0 == "POST" && s.1 == "/transmission/rpc")
    );
    assert_eq!(seen[0].3, r#"{"method":"session-stats"}"#);
    assert_eq!(header(&seen[0], "content-type"), Some("application/json"));

    // An app that keeps answering 409 is asked twice, never more.
    let (address, seen) = pretend_app(|_| {
        (
            "409 Conflict\r\nX-Transmission-Session-Id: again".into(),
            String::new(),
        )
    })
    .await;
    let failed = bottleship::integrations::run(&integration, &target(&address), None, 0).await;
    assert_eq!(failed, Err(bottleship::widgets::Problem::Status(409)));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn files_with_an_odd_form_sign_in_or_post_are_refused() {
    let base = |sign_in: &str, read: &str| {
        format!(
            r#"{{"format":1,"key":"t","name":"T","version":"1","needs_key":true,"sign_in":{sign_in},
            "reads":[{read}],"words":{{"w":"{{a|count}}"}},"actions":[]}}"#
        )
    };
    let read = r#"{"path":"/x","lines":[{"main":["w"]}]}"#;
    let good = base(
        r#"{"style":"form","path":"/api/auth/login","sign_out":"/api/auth/logout"}"#,
        read,
    );
    assert!(bottleship::integrations::read(good.as_bytes()).is_ok());
    for sign_in in [
        // Sign-out anywhere but beside the sign-in.
        r#"{"style":"form","path":"/api/auth/login","sign_out":"/api/torrents/delete"}"#,
        r#"{"style":"form","path":"/api/auth/login","sign_out":"/api/auth/login"}"#,
        r#"{"style":"form","path":"/a/../b"}"#,
        r#"{"style":"form","path":"/l","username_field":"a b"}"#,
        r#"{"style":"form","path":"/l","username_field":"x","password_field":"x"}"#,
    ] {
        let file = base(sign_in, read);
        assert!(
            bottleship::integrations::read(file.as_bytes()).is_err(),
            "{sign_in}"
        );
    }
    let basic = r#"{"style":"basic"}"#;
    for read in [
        r#"{"path":"/rpc","post":"not json","lines":[{"main":["w"]}]}"#,
        r#"{"path":"/rpc","post":"[1,2]","lines":[{"main":["w"]}]}"#,
        r#"{"path":"/rpc","session_header":"X-Id","lines":[{"main":["w"]}]}"#,
        r#"{"path":"/rpc","post":"{}","session_header":"Cookie","lines":[{"main":["w"]}]}"#,
        r#"{"path":"/rpc","post":"{}","session_header":"X Id","lines":[{"main":["w"]}]}"#,
    ] {
        let file = base(basic, read);
        assert!(
            bottleship::integrations::read(file.as_bytes()).is_err(),
            "{read}"
        );
    }
    let posted = base(
        basic,
        r#"{"path":"/rpc","post":"{\"method\":\"session-stats\"}","session_header":"X-Id","lines":[{"main":["w"]}]}"#,
    );
    // A plugin's file may post (#59): it then needs `post_to_app`, and
    // every request is shown exactly as sent.
    assert!(
        bottleship::integrations::read(posted.as_bytes())
            .unwrap()
            .posts()
    );
    let transmission = integration("transmission");
    let line = r#"POST /transmission/rpc {"method":"session-stats"}"#.to_string();
    assert!(transmission.paths().contains(&line));
    assert_eq!(transmission.posted_read_lines(), vec![line]);
}

#[tokio::test]
async fn cookies_and_the_password_never_show_on_a_tile() {
    // A plugin's form sign-in whose app echoes what it was sent.
    let file = r#"{"format":1,"key":"echo","name":"Echo","version":"1","needs_key":true,
        "sign_in":{"style":"form","path":"/login"},
        "reads":[{"path":"/items","rows":"","lines":[{"require":["{name|string}"],"main":["name"]}]}],
        "words":{"name":"{name|string}"},"actions":[]}"#;
    let integration = bottleship::integrations::read(file.as_bytes()).unwrap();
    let (address, _) = pretend_app(|request| match request.1.as_str() {
        "/login" => (
            "204 No Content\r\nSet-Cookie: SID=secretcookie123; path=/".into(),
            String::new(),
        ),
        _ => (
            "200 OK".into(),
            r#"[{"name":"secretcookie123"},{"name":"the password is hunter2hunter2"},{"name":"Debian"}]"#
                .into(),
        ),
    })
    .await;
    let lines = bottleship::integrations::run(
        &integration,
        &target(&address),
        Some("admin:hunter2hunter2"),
        0,
    )
    .await
    .unwrap();
    assert_eq!(texts(&lines), vec![("Debian".to_string(), String::new())]);
}

// ----- step 44: OpenWrt, a token in the posted body, device records --------

#[test]
fn unifi_os_says_how_clients_and_gear_are_doing_now() {
    // Network plan, part 2. From a real UniFi OS console (2026-11-29), with
    // every name, address and network name replaced.
    use bottleship::integrations::devices_from;
    let integration = built_in("unifi-os").unwrap();
    let read = |end: &str| {
        integration
            .reads
            .iter()
            .find(|read| read.path.ends_with(end))
            .unwrap()
    };
    let gear = devices_from(read("stat/device"), &recorded("unifi-os-stat-device.json")).unwrap();
    let gateway = gear
        .iter()
        .find(|device| device.name.as_deref() == Some("Gateway"))
        .unwrap();
    assert_eq!(gateway.now.internet, Some(true));
    assert_eq!(gateway.now.model.as_deref(), Some("UDMPRO"));
    assert_eq!(gateway.now.firmware.as_deref(), Some("6.0.19.36569"));
    assert_eq!(gateway.now.clients, Some(19));
    assert_eq!(
        (gateway.now.down, gateway.now.up),
        (Some(15910), Some(19346))
    );
    assert!(gateway.now.uptime.is_some_and(|uptime| uptime > 0));
    let access_point = gear
        .iter()
        .find(|device| device.name.as_deref() == Some("Access point"))
        .unwrap();
    assert_eq!(access_point.now.clients, Some(5));
    // A mesh access point reaches its uplink over Wi-Fi; the gateway by cable.
    assert_eq!(access_point.now.wireless_link, Some(true));
    assert_eq!(gateway.now.wireless_link, Some(false));
    let clients = devices_from(read("stat/sta"), &recorded("unifi-os-stat-sta.json")).unwrap();
    let wired = clients
        .iter()
        .find(|device| device.name.as_deref() == Some("device-1"))
        .unwrap();
    assert_eq!((wired.now.port, wired.now.wifi.as_deref()), (Some(1), None));
    assert_eq!(wired.now.experience, Some(100));
    let wireless = clients
        .iter()
        .find(|device| device.name.as_deref() == Some("device-2"))
        .unwrap();
    assert_eq!(wireless.now.wifi.as_deref(), Some("HomeNet"));
    assert!(wireless.now.down.is_some() && wireless.now.up.is_some());
    // The network and VLAN a client is on (UniFi's own fields), checked too.
    let on_vlan = serde_json::json!({"data": [
        {"mac": "02:00:00:00:00:0a", "is_wired": true, "network": "IoT", "vlan": 20},
        {"mac": "02:00:00:00:00:0b", "is_wired": true, "network": "\u{202e}", "vlan": 4095},
        {"mac": "02:00:00:00:00:0c", "is_wired": true, "vlan": 0}]});
    let found = devices_from(read("stat/sta"), &on_vlan).unwrap();
    let mac = |mac: &str| found.iter().find(|device| device.mac == mac).unwrap();
    assert_eq!(
        (
            mac("02:00:00:00:00:0a").now.network.as_deref(),
            mac("02:00:00:00:00:0a").now.vlan
        ),
        (Some("IoT"), Some(20))
    );
    assert_eq!(
        (
            mac("02:00:00:00:00:0b").now.network.as_deref(),
            mac("02:00:00:00:00:0b").now.vlan
        ),
        (None, None)
    );
    assert_eq!(mac("02:00:00:00:00:0c").now.vlan, None);
    // Odd values are left out, never kept as they came.
    let odd = serde_json::json!({"data": [{"mac": "02:00:00:00:00:09", "is_wired": true,
        "sw_port": 0, "uptime": -5, "satisfaction": 900, "tx_bytes-r": "fast",
        "essid": "\u{202e}"}]});
    let found = devices_from(read("stat/sta"), &odd).unwrap();
    assert_eq!(
        found[0].now,
        bottleship::integrations::devices::Now::default()
    );
}

#[test]
fn openwrt_host_hints_and_leases_become_checked_devices() {
    use bottleship::integrations::devices_from;
    let integration = built_in("openwrt").unwrap();
    // Recorded from OpenWrt 24.10.4 on dev-box, as the read-only user.
    let hints = recorded("openwrt-hints.json");
    let leases = recorded("openwrt-leases.json");
    let found = devices_from(&integration.reads[0], &hints).unwrap();
    assert_eq!(found.len(), 4);
    let phone = found
        .iter()
        .find(|device| device.mac == "3c:22:fb:12:34:56")
        .unwrap();
    assert_eq!(phone.name.as_deref(), Some("robins-phone"));
    assert_eq!(phone.ips[0].to_string(), "192.168.1.23");
    // A name with markup stays plain text (the page escapes it).
    assert!(
        found
            .iter()
            .any(|device| device.name.as_deref() == Some("<script>x</script>"))
    );
    assert_eq!(
        texts(&lines_from(&integration, &integration.reads[0], &hints, RECORDED_AT).unwrap()),
        vec![("4".to_string(), "Devices on the network".to_string())]
    );
    let from_leases = devices_from(&integration.reads[1], &leases).unwrap();
    assert_eq!(from_leases.len(), 2);
    // Access denied is an error, not an empty network.
    let denied: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Access denied"}}"#,
    )
    .unwrap();
    assert!(lines_from(&integration, &integration.reads[0], &denied, RECORDED_AT).is_err());
    assert!(devices_from(&integration.reads[0], &denied).is_err());
    assert!(devices_from(&integration.reads[1], &denied).is_err());
}

/// A pretend OpenWrt: `ubus` sign-in with a username and password, then
/// calls that must carry the session id inside what they post.
async fn pretend_openwrt(
    names: &'static str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(move |request| {
        let body: Value = serde_json::from_str(&request.3).unwrap_or(Value::Null);
        let params = &body["params"];
        let answer = if params[1] == "session" && params[2] == "login" {
            if params[3]["username"] == "bottleship" && params[3]["password"] == "pa\"ss:wörd" {
                r#"{"jsonrpc":"2.0","id":1,"result":[0,{"ubus_rpc_session":"5e55100000000000000000000000abcd"}]}"#.to_string()
            } else {
                r#"{"jsonrpc":"2.0","id":1,"result":[6]}"#.to_string()
            }
        } else if params[0] != "5e55100000000000000000000000abcd" {
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Access denied"}}"#.to_string()
        } else if params[2] == "getHostHints" {
            names.to_string()
        } else {
            r#"{"jsonrpc":"2.0","id":2,"result":[0,{"dhcp_leases":[{"macaddr":"02:00:00:00:00:09","hostname":"printer","ipaddr":"192.168.1.9"}]}]}"#.to_string()
        };
        ("200 OK\r\nContent-Type: application/json".into(), answer)
    })
    .await
}

#[tokio::test]
async fn openwrt_signs_in_and_sends_its_session_inside_each_call() {
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    let integration = built_in("openwrt").unwrap();
    // The session id itself as a device name, and a password echoed back:
    // neither reaches the page.
    let (address, seen) = pretend_openwrt(
        r#"{"jsonrpc":"2.0","id":2,"result":[0,{
            "AA:BB:CC:00:11:22":{"ipaddrs":["192.168.1.40"],"name":"tv"},
            "AA:BB:CC:00:11:23":{"ipaddrs":[],"name":"5e55100000000000000000000000abcd"},
            "AA:BB:CC:00:11:24":{"ipaddrs":[],"name":"pa\"ss:wörd"},
            "not-a-mac":{"ipaddrs":["192.168.1.99"],"name":"ghost"}}]}"#,
    )
    .await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("bottleship:pa\"ss:wörd"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    let macs: Vec<&str> = found.devices.iter().map(|d| d.mac.as_str()).collect();
    assert_eq!(macs, vec!["aa:bb:cc:00:11:22", "02:00:00:00:00:09"]);
    let seen = seen.lock().unwrap().clone();
    // The device lists, then what the router says about itself and its
    // Wi-Fi: this pretend router answers none of those, and they are
    // skipped.
    // The second answer a read wants beside its own was already given
    // to an earlier read: it is not asked for again.
    assert_eq!(seen.len(), 8, "a sign-in and seven calls, no sign-out");
    // The password went in escaped, inside the JSON.
    let login: Value = serde_json::from_str(&seen[0].3).unwrap();
    assert_eq!(login["params"][3]["password"], "pa\"ss:wörd");
    for call in &seen[1..] {
        let call: Value = serde_json::from_str(&call.3).unwrap();
        assert_eq!(call["params"][0], "5e55100000000000000000000000abcd");
    }
    // A wrong password: a 200 without a session is refused.
    let (address, seen) = pretend_openwrt("{}").await;
    let wrong = run_all(
        &integration,
        &target(&address),
        Some("bottleship:wrong"),
        RECORDED_AT,
        None,
    )
    .await;
    assert!(matches!(wrong, Err(Problem::Refused)));
    assert_eq!(seen.lock().unwrap().len(), 1, "no calls without a session");
    // A username holding `{password}` stays a username.
    let (address, seen) = pretend_openwrt("{}").await;
    let _ = run_all(
        &integration,
        &target(&address),
        Some("{password}x:secret\\\"pw"),
        RECORDED_AT,
        None,
    )
    .await;
    let login: Value = serde_json::from_str(&seen.lock().unwrap()[0].3).unwrap();
    assert_eq!(login["params"][3]["username"], "{password}x");
    assert_eq!(login["params"][3]["password"], "secret\\\"pw");
    // A key without a username is not sent at all.
    let bare = run_all(
        &integration,
        &target(&address),
        Some("justapassword"),
        RECORDED_AT,
        None,
    )
    .await;
    assert!(matches!(bare, Err(Problem::NoKey)));
}

#[test]
fn openwrt_names_its_router_and_counts_the_internet_line() {
    use bottleship::integrations::devices::{Kind, OwnRouter, merge};
    use bottleship::integrations::{devices_from, each_gathered, joined};
    let integration = built_in("openwrt").unwrap();
    let shape = |read: usize| integration.reads[read].devices.as_ref().unwrap();
    let mut own = OwnRouter::default();
    // Recorded from OpenWrt 25.12.7 in a virtual machine on 2026-12-23, as
    // the read-only user of docs/NETWORK.md, with invented devices.
    let all = recorded("openwrt-25-devices.json");
    // The host list has the router three times, once for each of its ports
    // with an address, and one real device.
    let hosts = serde_json::json!({"result": [0, {
        "52:54:00:AA:00:01": {"ipaddrs": ["192.168.1.1"]},
        "52:54:00:AA:00:02": {"ipaddrs": ["10.0.2.15"]},
        "52:54:00:AA:00:03": {"ipaddrs": ["192.168.8.1"], "name": "attic-router.lan"},
        "52:54:00:BB:01:02": {"ipaddrs": ["192.168.8.120"], "name": "living-room-tv.lan"}}]});
    let mut found = devices_from(&integration.reads[0], &hosts).unwrap();
    assert_eq!(found.len(), 4);
    let ports = devices_from(&integration.reads[2], &all).unwrap();
    assert!(ports.len() > 4, "every port with a hardware address");
    let ports = own.take(shape(2), ports);
    assert_eq!(ports.len(), 1, "only the home network's bridge is a device");
    assert_eq!(ports[0].mac, "52:54:00:aa:00:03");
    assert_eq!(ports[0].kind, Some(Kind::Router));
    for device in ports {
        merge(&mut found, device);
    }
    // The interface that leads to the internet, with its counters from the
    // second answer beside it.
    let line = &integration.reads[3];
    let mut interfaces = recorded("openwrt-25-interfaces.json");
    joined(&mut interfaces, line, line.join.as_ref().unwrap(), &all);
    let more = devices_from(line, &interfaces).unwrap();
    assert_eq!(more.len(), 1, "one interface has the default route");
    assert_eq!(more[0].now.internet, Some(true));
    assert_eq!(more[0].now.down_total, Some(267_902));
    assert_eq!(more[0].now.up_total, Some(4_530));
    found.extend(own.take(shape(3), more));
    for (read, answer) in [(4, "openwrt-25-board.json"), (5, "openwrt-25-info.json")] {
        let more = devices_from(&integration.reads[read], &recorded(answer)).unwrap();
        for device in own.take(shape(read), more) {
            merge(&mut found, device);
        }
    }
    // A device the router gave its address to, and one that set its own.
    let leases = serde_json::json!({"result": [0, {"dhcp_leases": [
        {"macaddr": "52:54:00:BB:01:02", "hostname": "living-room-tv", "ipaddr": "192.168.8.120"}]}]});
    let leases = devices_from(&integration.reads[1], &leases).unwrap();
    for device in own.take(shape(1), leases) {
        merge(&mut found, device);
    }
    merge(
        &mut found,
        devices_from(
            &integration.reads[0],
            &serde_json::json!({"result": [0, {
                "52:54:00:BB:02:02": {"ipaddrs": ["192.168.8.169"]}}]}),
        )
        .unwrap()
        .remove(0),
    );
    // A device on the router's Wi-Fi.
    let wifi = serde_json::json!([{"mac": "02:00:00:00:09:09", "signal": -20}]);
    let wifi = devices_from(&each_gathered(&integration.reads[6]), &wifi).unwrap();
    for device in own.take(shape(6), wifi) {
        merge(&mut found, device);
    }
    own.settle(&mut found);
    // The router once, the television and the Wi-Fi device: what the router
    // says of itself is no device of its own, and neither are its ports.
    let macs: Vec<&str> = found.iter().map(|device| device.mac.as_str()).collect();
    assert_eq!(
        macs,
        vec![
            "52:54:00:aa:00:03",
            "52:54:00:bb:01:02",
            "52:54:00:bb:02:02",
            "02:00:00:00:09:09"
        ]
    );
    // Wi-Fi devices and those with an address from the router hang off it;
    // where a device with its own address connects is not known.
    assert_eq!(found[3].uplink.as_deref(), Some("52:54:00:aa:00:03"));
    assert_eq!(found[1].uplink.as_deref(), Some("52:54:00:aa:00:03"));
    assert_eq!(found[2].uplink, None);
    // The host list calls the router by its lease name; its own name wins.
    let router = &found[0];
    assert_eq!(router.name.as_deref(), Some("attic-router"));
    assert_eq!(router.now.firmware.as_deref(), Some("25.12.7"));
    assert_eq!(router.now.uptime, Some(125));
    assert_eq!(router.now.internet, Some(true));
    assert_eq!(router.now.down_total, Some(267_902));
    // Counters are never kept, only the rate worked out from them.
    assert!(!router.now.to_stored().unwrap().contains("267902"));
    // Without a device called a router, what the router says goes nowhere.
    let mut alone =
        devices_from(&integration.reads[4], &recorded("openwrt-25-board.json")).unwrap();
    OwnRouter::default().settle(&mut alone);
    assert!(alone.is_empty());
    // Access denied (a read-only user made before these rights were asked
    // for) is an error for that read only: each of them may be skipped.
    let denied: Value = serde_json::from_str(
        r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"Access denied"}}"#,
    )
    .unwrap();
    for read in &integration.reads[2..] {
        assert!(read.optional);
        assert!(read.lines.is_empty());
        if read.each.is_none() {
            assert!(devices_from(read, &denied).is_err());
        }
    }
}

/// An OpenWrt box that only passes its home network on (no line of its own
/// to the internet: its default route goes out through `br-lan`) is an
/// access point on the map, not a second router. Made from the recorded
/// answers by moving the default route; not tried on such a box.
#[test]
fn an_openwrt_box_without_a_line_of_its_own_is_an_access_point() {
    use bottleship::integrations::devices::{Kind, OwnRouter, merge};
    use bottleship::integrations::{devices_from, each_gathered, joined};
    let integration = built_in("openwrt").unwrap();
    let shape = |read: usize| integration.reads[read].devices.as_ref().unwrap();
    let all = recorded("openwrt-25-devices.json");
    let mut interfaces = recorded("openwrt-25-interfaces.json");
    let list = interfaces["result"][1]["interface"].as_array_mut().unwrap();
    let route = list
        .iter_mut()
        .find(|interface| interface["interface"] == "wan")
        .unwrap()["route"]
        .take();
    list.iter_mut()
        .find(|interface| interface["interface"] == "lan")
        .unwrap()["route"] = route;
    let mut own = OwnRouter::default();
    let mut found = own.take(shape(2), devices_from(&integration.reads[2], &all).unwrap());
    let line = &integration.reads[3];
    joined(&mut interfaces, line, line.join.as_ref().unwrap(), &all);
    let more = devices_from(line, &interfaces).unwrap();
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].kind, Some(Kind::AccessPoint));
    found.extend(own.take(shape(3), more));
    let wifi = serde_json::json!([{"mac": "02:00:00:00:09:09", "signal": -20}]);
    let wifi = devices_from(&each_gathered(&integration.reads[6]), &wifi).unwrap();
    for device in own.take(shape(6), wifi) {
        merge(&mut found, device);
    }
    own.settle(&mut found);
    let ap = &found[0];
    assert_eq!(ap.mac, "52:54:00:aa:00:03");
    assert_eq!(ap.kind, Some(Kind::AccessPoint));
    // Its home network's bytes are not the internet's.
    assert_eq!(ap.now.internet, None);
    assert_eq!(ap.now.down_total, None);
    assert_eq!(ap.now.up_total, None);
    // Its Wi-Fi devices still hang off it.
    assert_eq!(found[1].uplink.as_deref(), Some("52:54:00:aa:00:03"));
}

#[test]
fn openwrt_wifi_devices_come_from_each_access_point_with_their_counters() {
    use bottleship::integrations::devices::Kind;
    use bottleship::integrations::{devices_from, each_gathered, each_rows};
    let integration = built_in("openwrt").unwrap();
    let read = &integration.reads[6];
    let each = read.each.as_ref().unwrap();
    // Recorded as above: one access point with one device on it, and the
    // same router's second radio joined to a network as a client.
    let rows = each_rows(
        &integration,
        read,
        each,
        &recorded("openwrt-25-wifi-ap.json"),
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    // A radio that is itself a client lists the access point it joined:
    // that is no device of this home's Wi-Fi.
    assert!(
        each_rows(
            &integration,
            read,
            each,
            &recorded("openwrt-25-wifi-client.json")
        )
        .is_none()
    );
    let found = devices_from(&each_gathered(read), &Value::Array(rows)).unwrap();
    assert_eq!(found.len(), 1);
    let laptop = &found[0];
    assert_eq!(laptop.mac, "02:00:00:00:01:00");
    assert_eq!(laptop.kind, Some(Kind::Wireless));
    assert_eq!(laptop.signal, Some(-20));
    assert_eq!(laptop.now.wifi.as_deref(), Some("Maple-Home"));
    assert_eq!(laptop.now.uptime, Some(554));
    // What the access point sent it is what it took down.
    assert_eq!(laptop.now.down_total, Some(513));
    assert_eq!(laptop.now.up_total, Some(1_917));
    assert_eq!(laptop.now.down, None, "one reading is no rate yet");
    // No Wi-Fi devices is an empty list, not an error.
    assert!(
        devices_from(&each_gathered(read), &Value::Array(Vec::new()))
            .unwrap()
            .is_empty()
    );
}

/// A pretend OpenWrt that answers as the recorded 25.12.7 did, with the
/// internet line's counters moved on by `moved` bytes.
async fn pretend_openwrt_25(
    moved: &'static std::sync::atomic::AtomicU64,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    static SAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static NO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pretend_openwrt_25_with(moved, &SAME, &NO).await
}

/// The same, where raising `restarts` ends every session made before (the
/// router's service restarted), and `no_wifi` takes the rights for the
/// Wi-Fi calls away (a user made with the earlier rights file).
async fn pretend_openwrt_25_with(
    moved: &'static std::sync::atomic::AtomicU64,
    restarts: &'static std::sync::atomic::AtomicU64,
    no_wifi: &'static std::sync::atomic::AtomicBool,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(move |request| {
        let session = format!(
            "5e5510000000000000000000000{:05}",
            restarts.load(std::sync::atomic::Ordering::SeqCst)
        );
        let body: Value = serde_json::from_str(&request.3).unwrap_or(Value::Null);
        let one = |call: &Value| -> Value {
            let params = &call["params"];
            let name = |method: &str| params[2] == method;
            if name("login") {
                return serde_json::json!({"jsonrpc":"2.0","id":1,
                    "result":[0,{"ubus_rpc_session":session}]});
            }
            if params[0] != session.as_str()
                || (params[1] == "iwinfo" && no_wifi.load(std::sync::atomic::Ordering::SeqCst))
            {
                return serde_json::json!({"jsonrpc":"2.0","id":2,
                    "error":{"code":-32002,"message":"Access denied"}});
            }
            if name("getHostHints") {
                recorded("openwrt-hints.json")
            } else if name("getDHCPLeases") {
                recorded("openwrt-leases.json")
            } else if name("getNetworkDevices") {
                let mut all = recorded("openwrt-25-devices.json");
                // The trial router's second radio played the Wi-Fi device.
                // Listed as a port of the router it would be no device.
                all["result"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("phy1-sta0");
                let stats = &mut all["result"][1]["eth1"]["stats"];
                let moved = moved.load(std::sync::atomic::Ordering::SeqCst);
                stats["rx_bytes"] = (stats["rx_bytes"].as_u64().unwrap() + moved).into();
                all
            } else if name("dump") {
                recorded("openwrt-25-interfaces.json")
            } else if name("board") {
                recorded("openwrt-25-board.json")
            } else if params[1] == "system" && name("info") {
                recorded("openwrt-25-info.json")
            } else if name("devices") {
                recorded("openwrt-25-wifi-list.json")
            } else if params[3]["device"] == "phy0-ap0" {
                let both = recorded("openwrt-25-wifi-ap.json");
                both[if name("info") { 0 } else { 1 }].clone()
            } else {
                let both = recorded("openwrt-25-wifi-client.json");
                both[if name("info") { 0 } else { 1 }].clone()
            }
        };
        let answer = match &body {
            Value::Array(calls) => Value::Array(calls.iter().map(one).collect()),
            call => one(call),
        };
        (
            "200 OK\r\nContent-Type: application/json".into(),
            answer.to_string(),
        )
    })
    .await
}

#[tokio::test]
async fn openwrt_gives_the_map_its_router_and_a_rate_from_two_readings() {
    use bottleship::integrations::devices::Kind;
    use bottleship::integrations::{run_again, run_all};
    use bottleship::network::counters::{Asker, Readings};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    static MOVED: AtomicU64 = AtomicU64::new(0);
    let integration = built_in("openwrt").unwrap();
    // What a join posts is written out again like what a read posts, so
    // the two are seen to be the same question (they were not, and the
    // router was asked for its ports twice in every look).
    assert_eq!(
        integration.reads[3].join.as_ref().unwrap().post,
        integration.reads[2].post
    );
    let (address, seen) = pretend_openwrt_25(&MOVED).await;
    let key = Some("bottleship:trial-pass-7");
    let mut found = run_all(&integration, &target(&address), key, RECORDED_AT, None)
        .await
        .unwrap();
    // A sign-in, the two lists, the router's four answers (the second
    // answer one of them wants beside it is not asked twice), the list of
    // radios and one call for each.
    assert_eq!(seen.lock().unwrap().len(), 10);
    assert!(found.devices.iter().all(|device| !device.mac.is_empty()));
    let router = |devices: &[bottleship::integrations::devices::Device]| {
        devices
            .iter()
            .find(|device| device.kind == Some(Kind::Router))
            .cloned()
            .unwrap()
    };
    assert_eq!(router(&found.devices).name.as_deref(), Some("attic-router"));
    assert_eq!(router(&found.devices).mac, "52:54:00:aa:00:03");
    assert_eq!(
        found
            .devices
            .iter()
            .filter(|device| device.kind == Some(Kind::Wireless))
            .count(),
        1,
        "the access point's device, not the client radio's access point"
    );
    let on_wifi = found
        .devices
        .iter()
        .find(|device| device.kind == Some(Kind::Wireless))
        .unwrap();
    assert_eq!(on_wifi.uplink.as_deref(), Some("52:54:00:aa:00:03"));
    // The first reading is no rate; three seconds and 600 000 bytes later
    // the internet line is at 200 000 bytes a second.
    let mut readings = Readings::default();
    let start = Instant::now();
    readings.settle(Asker::Live, 1, &mut found.devices, start);
    assert_eq!(router(&found.devices).now.down, None);
    MOVED.store(600_000, Ordering::SeqCst);
    // The map asks again within seconds: the same session, no new sign-in,
    // and only what gives a rate (the router's ports, the line to the
    // internet, the radios), not the names and leases.
    let lean = bottleship::network::live::for_rates(&integration);
    assert_eq!(lean.reads.len(), 3);
    let mut kept = None;
    for _ in 0..2 {
        let before = seen.lock().unwrap().len();
        found = run_again(&lean, &target(&address), key, RECORDED_AT, &mut kept)
            .await
            .unwrap();
        let calls = seen.lock().unwrap().len() - before;
        assert!(calls <= 6, "{calls} calls for one look of the open map");
    }
    let sign_ins = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|request| request.3.contains("\"login\""))
        .count();
    assert_eq!(
        sign_ins, 2,
        "one for the first run, one kept for the next two"
    );
    readings.settle(
        Asker::Live,
        1,
        &mut found.devices,
        start + Duration::from_secs(3),
    );
    assert_eq!(router(&found.devices).now.down, Some(200_000));
    assert_eq!(router(&found.devices).now.up, Some(0));
}

/// The open map against a router whose service restarts, and against a
/// user without the Wi-Fi rights (review, 2026-12-24).
#[tokio::test]
async fn the_open_map_signs_in_again_after_a_restart_and_leaves_out_what_it_may_not_read() {
    use bottleship::integrations::devices::{Device, Kind};
    use bottleship::network::counters::{Asker, Readings};
    use bottleship::network::live::{Held, for_rates};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    static MOVED: AtomicU64 = AtomicU64::new(0);
    static RESTARTS: AtomicU64 = AtomicU64::new(0);
    static NO_WIFI: AtomicBool = AtomicBool::new(false);
    let lean = for_rates(&built_in("openwrt").unwrap());
    let (address, seen) = pretend_openwrt_25_with(&MOVED, &RESTARTS, &NO_WIFI).await;
    let target = target(&address);
    let key = Some("bottleship:trial-pass-7");
    let sign_ins = || {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|request| request.3.contains("\"login\""))
            .count()
    };
    let down = |devices: &[Device]| {
        devices
            .iter()
            .find(|device| device.kind == Some(Kind::Router))
            .and_then(|router| router.now.down)
    };
    let start = Instant::now();
    let after = |seconds: u64| start + Duration::from_secs(seconds);
    let mut held = Held::default();
    let mut readings = Readings::default();
    // Two looks three seconds apart: one sign-in, and a rate.
    let mut found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(0))
        .await
        .unwrap();
    readings.settle(Asker::Live, 1, &mut found, after(0));
    MOVED.store(300_000, Ordering::SeqCst);
    let mut found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(3))
        .await
        .unwrap();
    readings.settle(Asker::Live, 1, &mut found, after(3));
    assert_eq!(down(&found), Some(100_000));
    assert_eq!(sign_ins(), 1);
    // The router's service restarts: the session is gone. That look gives
    // nothing, the next signs in afresh, and the one after has a rate again.
    RESTARTS.store(1, Ordering::SeqCst);
    let found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(6))
        .await
        .unwrap();
    assert!(found.is_empty());
    assert_eq!(sign_ins(), 1);
    assert!(!held.waits());
    let mut found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(9))
        .await
        .unwrap();
    readings.settle(Asker::Live, 1, &mut found, after(9));
    assert_eq!(sign_ins(), 2);
    MOVED.store(900_000, Ordering::SeqCst);
    let mut found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(12))
        .await
        .unwrap();
    readings.settle(Asker::Live, 1, &mut found, after(12));
    assert_eq!(down(&found), Some(200_000));
    assert_eq!(sign_ins(), 2);
    // The Wi-Fi rights are taken away. The look that meets it drops the
    // session; the next, freshly signed in, learns the key may not read
    // that; from then on the rest is asked with one session and still
    // gives the internet line's rate.
    NO_WIFI.store(true, Ordering::SeqCst);
    for seconds in [15, 18, 21] {
        let mut found = held
            .look("Router", &lean, &target, key, RECORDED_AT, after(seconds))
            .await
            .unwrap();
        readings.settle(Asker::Live, 1, &mut found, after(seconds));
    }
    assert_eq!(sign_ins(), 4);
    let before = seen.lock().unwrap().len();
    MOVED.store(1_200_000, Ordering::SeqCst);
    let mut found = held
        .look("Router", &lean, &target, key, RECORDED_AT, after(24))
        .await
        .unwrap();
    readings.settle(Asker::Live, 1, &mut found, after(24));
    assert_eq!(down(&found), Some(100_000));
    assert_eq!(
        sign_ins(),
        4,
        "no new sign-in once the Wi-Fi read is left out"
    );
    assert_eq!(
        seen.lock().unwrap().len() - before,
        2,
        "the ports and the line to the internet, no Wi-Fi call"
    );
}

#[test]
fn only_built_in_files_may_list_devices_or_post_a_token() {
    use bottleship::integrations::read;
    let openwrt = include_str!("../integrations/openwrt.json");
    assert!(read(openwrt.as_bytes()).is_err());
    let base = |sign_in: &str, read_part: &str| {
        format!(
            r#"{{"format":1,"key":"x-test","name":"X","version":"1","sign_in":{sign_in},
            "reads":[{read_part}],"words":{{"w":"n"}}}}"#
        )
    };
    let lines = r#""lines":[{"main":["w"]}]"#;
    // Devices from an uploaded file: refused.
    let devices = base(
        r#"{"style":"bearer"}"#,
        &format!(r#"{{"path":"/a","rows":"r",{lines},"devices":{{"mac":"m"}}}}"#),
    );
    assert!(read(devices.as_bytes()).is_err());
    // A plain read is still fine.
    let plain = base(
        r#"{"style":"bearer"}"#,
        &format!(r#"{{"path":"/a",{lines}}}"#),
    );
    assert!(read(plain.as_bytes()).is_ok());
    // A login with both `{key}` and `{username}`, a header and a body token,
    // or a body token without a header for `into: header`: refused.
    for sign_in in [
        r#"{"style":"login","path":"/l","body":"{\"a\":\"{key}\",\"u\":\"{username}\",\"p\":\"{password}\"}","token":"t","header":"X-T"}"#,
        r#"{"style":"login","path":"/l","body":"{\"a\":\"{key}\"}","token":"t","header":"X-T","into":"body"}"#,
        r#"{"style":"login","path":"/l","body":"{\"a\":\"{key}\"}","token":"t"}"#,
    ] {
        assert!(
            read(base(sign_in, &format!(r#"{{"path":"/a",{lines}}}"#)).as_bytes()).is_err(),
            "{sign_in}"
        );
    }
    // `{username}` and `{password}` with a header token: fine.
    let pair = base(
        r#"{"style":"login","path":"/l","body":"{\"u\":\"{username}\",\"p\":\"{password}\"}","token":"t","header":"X-T"}"#,
        &format!(r#"{{"path":"/a",{lines}}}"#),
    );
    assert!(
        read(pair.as_bytes()).is_ok(),
        "{:?}",
        read(pair.as_bytes()).err()
    );
}

// ----- step 44: UniFi (the classic API, cookie sign-in) ----------------------

/// A pretend UniFi Network Server. Its answers follow UniFi's documented
/// format; the real one on dev-box has no devices to report (no hardware),
/// so these lists are made up.
async fn pretend_unifi() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(|request| match request.1.as_str() {
        "/api/login" => {
            let body: Value = serde_json::from_str(&request.3).unwrap_or(Value::Null);
            if body["username"] == "bottleship" && body["password"] == "ui pass\"word" {
                (
                    "200 OK\r\nSet-Cookie: unifises=s3ssion0123456789; Path=/; Secure; HttpOnly".into(),
                    r#"{"meta":{"rc":"ok"},"data":[]}"#.into(),
                )
            } else {
                ("400 Bad Request".into(), r#"{"meta":{"rc":"error","msg":"api.err.Invalid"},"data":[]}"#.into())
            }
        }
        _ if header(request, "cookie") != Some("unifises=s3ssion0123456789") => {
            ("401 Unauthorized".into(), r#"{"meta":{"rc":"error","msg":"api.err.LoginRequired"}}"#.into())
        }
        "/api/logout" => ("200 OK".into(), r#"{"meta":{"rc":"ok"},"data":[]}"#.into()),
        "/api/s/default/stat/device" => ("200 OK".into(), r#"{"meta":{"rc":"ok"},"data":[
            {"mac":"fc:ec:da:00:00:01","ip":"192.168.1.2","name":"Gateway","type":"ugw","uplink":{"rx_bytes-r":1250000.5,"tx_bytes-r":250000}},
            {"mac":"fc:ec:da:00:00:02","ip":"192.168.1.3","name":"Office switch","type":"usw","uplink":{"uplink_mac":"fc:ec:da:00:00:01","rx_bytes-r":900,"tx_bytes-r":800}},
            {"mac":"fc:ec:da:00:00:03","ip":"192.168.1.4","name":"Hall AP","type":"uap","uplink":{"uplink_mac":"fc:ec:da:00:00:02"}}]}"#.into()),
        "/api/s/default/stat/sta" => ("200 OK".into(), r#"{"meta":{"rc":"ok"},"data":[
            {"mac":"3c:22:fb:12:34:56","ip":"192.168.1.23","hostname":"robins-phone","is_wired":false,"ap_mac":"fc:ec:da:00:00:03","signal":-58},
            {"mac":"00:11:32:aa:bb:cc","ip":"192.168.1.10","hostname":"nas","is_wired":true,"sw_mac":"fc:ec:da:00:00:02"}]}"#.into()),
        _ => ("404 Not Found".into(), String::new()),
    })
    .await
}

#[tokio::test]
async fn unifi_signs_in_with_a_cookie_and_maps_devices_and_clients() {
    use bottleship::integrations::devices::Kind;
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    let integration = built_in("unifi").unwrap();
    let (address, seen) = pretend_unifi().await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("bottleship:ui pass\"word"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&found.lines),
        vec![
            ("3".to_string(), "UniFi devices".to_string()),
            ("2".to_string(), "Clients connected".to_string()),
        ]
    );
    let by = |mac: &str| found.devices.iter().find(|d| d.mac == mac).unwrap();
    assert_eq!(by("fc:ec:da:00:00:01").kind, Some(Kind::Router));
    assert_eq!(by("fc:ec:da:00:00:03").kind, Some(Kind::AccessPoint));
    assert_eq!(
        by("fc:ec:da:00:00:03").uplink.as_deref(),
        Some("fc:ec:da:00:00:02")
    );
    let phone = by("3c:22:fb:12:34:56");
    assert_eq!(
        (phone.kind, phone.signal),
        (Some(Kind::Wireless), Some(-58))
    );
    assert_eq!(phone.uplink.as_deref(), Some("fc:ec:da:00:00:03"));
    assert_eq!(
        by("00:11:32:aa:bb:cc").uplink.as_deref(),
        Some("fc:ec:da:00:00:02")
    );
    // The password went in as JSON; the session cookie went back on reads.
    let seen = seen.lock().unwrap().clone();
    let login: Value = serde_json::from_str(&seen[0].3).unwrap();
    assert_eq!(login["password"], "ui pass\"word");
    assert!(
        seen[1..]
            .iter()
            .all(|read| header(read, "cookie") == Some("unifises=s3ssion0123456789"))
    );
    // Signed out afterwards, with its cookie.
    let last = seen.last().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str()), ("POST", "/api/logout"));
    // A wrong password (UniFi says 400) is refused, and nothing else is asked.
    let (address, seen) = pretend_unifi().await;
    let wrong = run_all(
        &integration,
        &target(&address),
        Some("bottleship:nope"),
        RECORDED_AT,
        None,
    )
    .await;
    assert!(matches!(wrong, Err(Problem::Refused)));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_unifi_graph_reads_the_gateways_internet_speed_only() {
    use bottleship::integrations::{lines_and_numbers, run_graph};
    use bottleship::widgets::Problem;
    let integration = built_in("unifi").unwrap();
    let (address, seen) = pretend_unifi().await;
    let mut found = run_graph(
        &integration,
        &target(&address),
        Some("bottleship:ui pass\"word"),
        RECORDED_AT,
    )
    .await
    .unwrap();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    // The switch's own link is not the internet.
    assert_eq!(
        found,
        [
            ("download".to_string(), 1_250_000.5),
            ("upload".to_string(), 250_000.0)
        ]
    );
    // One list is read, not the clients'.
    let asked: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|one| one.1.clone())
        .collect();
    assert_eq!(
        asked,
        ["/api/login", "/api/s/default/stat/device", "/api/logout"]
    );

    // No gateway, or one that says no speed: no reading, never a 0.
    for key in ["unifi", "unifi-os"] {
        let integration = built_in(key).unwrap();
        let read = &integration.views["graph"][0];
        let numbers = |answer: &str| {
            let answer: Value = serde_json::from_str(answer).unwrap();
            lines_and_numbers(&integration, read, &answer, RECORDED_AT).map(|found| found.1)
        };
        for nothing in [
            r#"{"data":[]}"#,
            r#"{"data":[{"type":"usw","uplink":{"rx_bytes-r":9,"tx_bytes-r":8}}]}"#,
            r#"{"data":[{"type":"udm","uplink":{"up":false}}]}"#,
        ] {
            assert!(
                matches!(numbers(nothing), Err(Problem::Unreadable)),
                "{key}: {nothing}"
            );
        }
        // A gateway whose line is quiet does say 0.
        let quiet =
            numbers(r#"{"data":[{"type":"uxg","uplink":{"rx_bytes-r":0,"tx_bytes-r":0}}]}"#);
        assert!(quiet.unwrap().contains(&("download".to_string(), 0.0)));
    }
}

// ----- step 52 (f151): UniFi OS consoles (Dream Machine, Cloud Gateway) -----

/// A pretend UniFi OS console, as a Dream Machine answers an API key made on
/// its Integrations page: the key in an X-API-KEY header, the Network app
/// under /proxy/network, 401 for anything else. The lists are made up.
async fn pretend_unifi_os() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(|request| match request.1.as_str() {
        _ if header(request, "x-api-key") != Some("k3yFr0mTheIntegrationsPage0000ab") => {
            ("401 Unauthorized".into(), String::new())
        }
        "/proxy/network/api/s/default/stat/device" => ("200 OK".into(), r#"{"meta":{"rc":"ok"},"data":[
            {"mac":"24:5a:4c:00:00:01","ip":"203.0.113.7","lan_ip":"192.168.1.1","name":"Dream Machine Pro","type":"udm"},
            {"mac":"24:5a:4c:00:00:02","ip":"192.168.1.5","name":"Living room AP","type":"uap","uplink":{"uplink_mac":"24:5a:4c:00:00:01"}}]}"#.into()),
        "/proxy/network/api/s/default/stat/sta" => ("200 OK".into(), r#"{"meta":{"rc":"ok"},"data":[
            {"mac":"3c:22:fb:12:34:56","ip":"192.168.1.23","hostname":"robins-phone","is_wired":false,"ap_mac":"24:5a:4c:00:00:02","signal":-61}]}"#.into()),
        _ => ("404 Not Found".into(), String::new()),
    })
    .await
}

#[tokio::test]
async fn a_unifi_os_console_reads_under_proxy_network_with_its_api_key() {
    use bottleship::integrations::devices::Kind;
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    let integration = built_in("unifi-os").unwrap();
    let (address, seen) = pretend_unifi_os().await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("k3yFr0mTheIntegrationsPage0000ab"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&found.lines),
        vec![
            ("2".to_string(), "UniFi devices".to_string()),
            ("1".to_string(), "Clients connected".to_string()),
        ]
    );
    let by = |mac: &str| found.devices.iter().find(|d| d.mac == mac).unwrap();
    assert_eq!(by("24:5a:4c:00:00:01").kind, Some(Kind::Router));
    // The gateway's home address comes first, before its internet one.
    assert_eq!(
        by("24:5a:4c:00:00:01").ips[0],
        "192.168.1.1".parse::<std::net::IpAddr>().unwrap()
    );
    let phone = by("3c:22:fb:12:34:56");
    assert_eq!(
        (phone.kind, phone.signal),
        (Some(Kind::Wireless), Some(-61))
    );
    assert_eq!(phone.uplink.as_deref(), Some("24:5a:4c:00:00:02"));
    // Only reads: no sign-in or sign-out, every request a GET.
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .all(|s| s.0 == "GET" && s.1.starts_with("/proxy/network/"))
    );
    // The key never shows on the tile.
    assert!(!format!("{:?}", found.lines).contains("k3yFr0m"));
    // A wrong key (401) is refused.
    let (address, _) = pretend_unifi_os().await;
    let wrong = run_all(
        &integration,
        &target(&address),
        Some("nope"),
        RECORDED_AT,
        None,
    )
    .await;
    assert!(matches!(wrong, Err(Problem::Refused)));
}

// ----- step 45a: sums over every row, sizes and speeds ------------------------

#[test]
fn sums_add_up_every_row_of_the_answer_not_only_the_shown_ones() {
    let file = r#"{
      "format": 1, "key": "summing", "name": "Summing", "version": "1.0.0", "needs_key": false,
      "reads": [{
        "path": "/queue", "rows": "torrents", "summary": true, "limit": 1,
        "sums": { "down": "dlspeed", "left": "amount_left" },
        "lines": [{ "main": ["count"], "detail": ["speed", "left"], "look": "number" }]
      }],
      "words": { "count": "{count|count} downloading", "speed": "{down|speed}",
                 "left": "{left|size} left" }
    }"#;
    let integration = bottleship::integrations::read(file.as_bytes()).unwrap();
    // 600 rows: more than a tile ever shows (500); every one is counted and added.
    let rows: Vec<Value> = (0..600)
        .map(|n| {
            serde_json::json!({
                "dlspeed": if n == 0 { serde_json::json!("not a number") } else { serde_json::json!(21_670) },
                "amount_left": 1_073_741_824u64 / 600
            })
        })
        .collect();
    let answer = serde_json::json!({ "torrents": rows });
    let lines = lines_from(&integration, &integration.reads[0], &answer, 0).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].main, "600 downloading");
    // 599 × 21,670 B/s = 12.4 MB/s; the text row counts as 0.
    assert_eq!(lines[0].sub, "12.4 MB/s · 1.0 GB left");
    // The same numbers are what the history keeps (step 49b).
    let (_, numbers) = bottleship::integrations::lines_and_numbers(
        &integration,
        &integration.reads[0],
        &answer,
        0,
    )
    .unwrap();
    assert_eq!(
        numbers,
        [
            ("count".to_string(), 600.0),
            ("down".to_string(), 599.0 * 21_670.0),
            (
                "left".to_string(),
                600.0 * f64::from(1_073_741_824u32 / 600)
            ),
        ]
    );
    // Sums need a summary over rows, a fair name and path, and at most 8.
    for bad in [
        r#""summary": false, "sums": {"down": "dlspeed"}"#,
        r#""summary": true, "sums": {"count": "dlspeed"}"#,
        r#""summary": true, "sums": {"down": "a..b"}"#,
        r#""summary": true, "sums": {"a":"x","b":"x","c":"x","d":"x","e":"x","f":"x","g":"x","h":"x","i":"x"}"#,
    ] {
        let file = format!(
            r#"{{"format": 1, "key": "summing", "name": "Summing", "version": "1.0.0", "needs_key": false,
               "reads": [{{"path": "/q", "rows": "t", {bad},
                          "lines": [{{"main": ["count"]}}]}}],
               "words": {{"count": "{{count}}"}}}}"#
        );
        assert!(
            bottleship::integrations::read(file.as_bytes()).is_err(),
            "{bad}"
        );
    }
}

// ----- step 45b: Whisparr v2 and v3 (answers recorded from the real apps,
// 2026-11-20, titles and names replaced) ---------------------------------------

#[test]
fn whisparr_v2_shows_coming_scenes_by_their_plain_release_date() {
    let integration = built_in("whisparr").unwrap();
    let calendar = recorded("whisparr.json");
    let now = 1_795_089_600;
    let lines = lines_from(&integration, &integration.reads[1], &calendar, now).unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| (l.main.as_str(), l.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Studio A", "Scene 1"),
            ("Studio A", "Scene 2"),
            ("Studio A", "Scene 3")
        ]
    );
    // Each plain date was read as that day's start (2026-11-19 00:00 UTC first).
    assert_eq!(lines[0].at, Some(1_795_046_400));
    let queue = recorded("whisparr-queue.json");
    let lines = lines_from(&integration, &integration.reads[2], &queue, now).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("3", "Downloading")
    );
    // An empty queue says nothing.
    let empty: Value = serde_json::json!({"page": 1, "totalRecords": 0, "records": []});
    assert!(
        lines_from(&integration, &integration.reads[2], &empty, now)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn each_whisparr_file_refuses_the_other_version() {
    // Recorded status answers from the real v2 and v3 (2026-11-20).
    let v2 = recorded("whisparr-status.json");
    let v3 = recorded("whisparr3-status.json");
    let two = built_in("whisparr").unwrap();
    let three = built_in("whisparr3").unwrap();
    assert!(
        lines_from(&two, &two.reads[0], &v2, RECORDED_AT)
            .unwrap()
            .is_empty()
    );
    assert!(
        lines_from(&three, &three.reads[0], &v3, RECORDED_AT)
            .unwrap()
            .is_empty()
    );
    // The wrong one says the answer isn't what this app sends, not "nothing coming up".
    assert!(lines_from(&two, &two.reads[0], &v3, RECORDED_AT).is_err());
    assert!(lines_from(&three, &three.reads[0], &v2, RECORDED_AT).is_err());
    let sonarr = serde_json::json!({"appName": "Sonarr", "version": "4.0.0"});
    assert!(lines_from(&two, &two.reads[0], &sonarr, RECORDED_AT).is_err());
}

#[test]
fn whisparr_v3_shows_coming_releases_with_their_studio() {
    let integration = built_in("whisparr3").unwrap();
    let calendar = recorded("whisparr3.json");
    let lines = lines_from(&integration, &integration.reads[1], &calendar, RECORDED_AT).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("Feature one", "Studio B")
    );
}

#[test]
fn sportarr_shows_coming_events_by_league() {
    // Recorded from the real Sportarr 4.1 with Formula 1 added (2026-11-20).
    let integration = built_in("sportarr").unwrap();
    let calendar = recorded("sportarr.json");
    let lines = lines_from(&integration, &integration.reads[0], &calendar, RECORDED_AT).unwrap();
    assert_eq!(lines.len(), 3);
    assert!(
        lines
            .iter()
            .all(|line| line.main == "Formula 1" && line.at.is_some())
    );
    assert!(lines[0].sub.contains("Las Vegas Grand Prix"));
    assert!(lines.windows(2).all(|pair| pair[0].at <= pair[1].at));
}

#[test]
fn bookshelf_shows_coming_books_with_their_author() {
    // Recorded from the real Bookshelf (Readarr fork) 0.4.21 (2026-11-20), titles replaced.
    let integration = built_in("bookshelf").unwrap();
    let calendar = recorded("bookshelf.json");
    let lines = lines_from(&integration, &integration.reads[0], &calendar, RECORDED_AT).unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| (l.main.as_str(), l.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Book 1", "Author A"),
            ("Book 2", "Author A"),
            ("Book 3", "Author A")
        ]
    );
}

#[test]
fn kapowarr_shows_its_library_and_queue() {
    let integration = built_in("kapowarr").unwrap();
    // Recorded from the real Kapowarr 1.3.2 (2026-11-20): an empty library.
    let empty = recorded("kapowarr-stats.json");
    let lines = lines_from(&integration, &integration.reads[0], &empty, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("0", "Volumes · 0 of 0 issues")
    );
    // The same shape with a library (made up).
    let full = serde_json::json!({"error": null, "result": {"volumes": 12, "monitored": 10,
        "unmonitored": 2, "issues": 340, "downloaded_issues": 301, "files": 301,
        "total_file_size": 48_318_382_080u64}});
    let lines = lines_from(&integration, &integration.reads[0], &full, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("12", "Volumes · 301 of 340 issues · 45.0 GB")
    );
    // Its error answer (no result) isn't a library of nothing.
    let error = serde_json::json!({"error": "ApiKeyInvalid", "result": {}});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
    let queue = serde_json::json!({"error": null, "result": [{"id": 1}, {"id": 2}]});
    let lines = lines_from(&integration, &integration.reads[1], &queue, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("2", "Downloading")
    );
}

#[test]
fn listenarr_shows_its_storage_and_queue() {
    let integration = built_in("listenarr").unwrap();
    // Recorded from the real Listenarr (canary, 2026-11-20). Its library has no count to read,
    // and the whole list could pass the 1 MB answer limit, so it isn't counted (review).
    let storage = recorded("listenarr-storage.json");
    let lines = lines_from(&integration, &integration.reads[0], &storage, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "Storage");
    assert!(
        lines[0].sub.ends_with(" free of 197 GB"),
        "{}",
        lines[0].sub
    );
    assert!(matches!(
        lines[0].look,
        bottleship::widgets::Look::Bar { .. }
    ));
    let queue = recorded("listenarr-queue.json");
    assert!(
        lines_from(&integration, &integration.reads[1], &queue, RECORDED_AT)
            .unwrap()
            .is_empty()
    );
    let busy = serde_json::json!({"items": [{"id": "a"}], "clients": []});
    let lines = lines_from(&integration, &integration.reads[1], &busy, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("1", "Downloading")
    );
}

#[test]
fn komga_counts_series_books_and_unread() {
    // Recorded from the real Komga with a small library (2026-11-20).
    let integration = built_in("komga").unwrap();
    let unread = recorded("komga-unread.json");
    let lines = lines_from(&integration, &integration.reads[2], &unread, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("2", "Unread")
    );
    let lines = lines_from(&integration, &integration.reads[1], &unread, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("2", "Books")
    );
    // An answer without a count (an error page in JSON) isn't "0 series".
    let error = serde_json::json!({"status": 401, "error": "Unauthorized"});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
}

#[test]
fn stash_shows_its_library_from_one_posted_query() {
    let integration = built_in("stash").unwrap();
    // Recorded from the real Stash 0.32 (2026-11-20): an empty library.
    let empty = recorded("stash.json");
    let lines = lines_from(&integration, &integration.reads[0], &empty, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("0", "Scenes")
    );
    let full = serde_json::json!({"data": {"stats": {"scene_count": 1234, "scenes_size": 1_649_267_441_664u64,
        "scenes_duration": 1_234_567.8, "image_count": 50, "performer_count": 3, "studio_count": 2}}});
    let lines = lines_from(&integration, &integration.reads[0], &full, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "1,234");
    assert_eq!(lines[0].sub, "Scenes · 1.5 TB · 14 d 6 h");
    assert_eq!(
        (lines[1].main.as_str(), lines[1].sub.as_str()),
        ("50", "Images")
    );
    // GraphQL's error answer isn't an empty library.
    let error = serde_json::json!({"errors": [{"message": "x"}], "data": null});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
}

#[test]
fn audiobookshelf_counts_libraries_and_people_listening() {
    // Recorded from the real Audiobookshelf 2.38 (2026-11-20), one library, nobody listening.
    let integration = built_in("audiobookshelf").unwrap();
    let libraries = recorded("audiobookshelf-libraries.json");
    let lines = lines_from(&integration, &integration.reads[0], &libraries, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("1", "Libraries")
    );
    let online = recorded("audiobookshelf-online.json");
    assert!(
        lines_from(&integration, &integration.reads[1], &online, RECORDED_AT)
            .unwrap()
            .is_empty()
    );
    let busy = serde_json::json!({"usersOnline": [{"id": "u"}], "openSessions": [{"id": "s1"}, {"id": "s2"}]});
    let lines = lines_from(&integration, &integration.reads[1], &busy, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("2", "Listening now")
    );
}

#[test]
fn jellyfin_and_plex_streams_carry_the_same_table_cells() {
    let jellyfin = built_in("jellyfin").unwrap();
    let read = jellyfin
        .reads
        .iter()
        .find(|read| read.path.starts_with("/Sessions"))
        .unwrap();
    let sessions = serde_json::json!([{"UserName": "robin", "DeviceName": "Firefox",
        "NowPlayingItem": {"Name": "Film", "RunTimeTicks": 1000},
        "PlayState": {"PositionTicks": 500, "IsPaused": false}}]);
    let lines = lines_from(&jellyfin, read, &sessions, RECORDED_AT).unwrap();
    let labels: Vec<(&str, &str)> = lines[0]
        .cells
        .iter()
        .map(|cell| (cell.label.as_str(), cell.text.as_str()))
        .collect();
    assert_eq!(
        labels,
        [
            ("User", "robin"),
            ("Player", "Firefox"),
            ("Watched", "50%"),
            ("State", "Playing")
        ]
    );
    let plex = built_in("plex").unwrap();
    let sessions = serde_json::json!({"MediaContainer": {"Metadata": [{"title": "Film",
        "type": "movie", "viewOffset": 250, "duration": 1000,
        "User": {"title": "kim"}, "Player": {"title": "TV", "state": "paused"}}]}});
    let lines = lines_from(&plex, &plex.reads[0], &sessions, RECORDED_AT).unwrap();
    let labels: Vec<(&str, &str)> = lines[0]
        .cells
        .iter()
        .map(|cell| (cell.label.as_str(), cell.text.as_str()))
        .collect();
    assert_eq!(
        labels,
        [
            ("User", "kim"),
            ("Player", "TV"),
            ("Watched", "25%"),
            ("State", "Paused")
        ]
    );
}

// ----- step 45c: apps the engine additions unlock ------------------------------

#[test]
fn vaultwarden_counts_users_from_its_admin_page() {
    // Recorded from the real Vaultwarden (2026-11-20) with one invited user, emails replaced.
    let integration = built_in("vaultwarden").unwrap();
    assert!(integration.private);
    let users = recorded("vaultwarden-users.json");
    let lines = lines_from(&integration, &integration.reads[0], &users, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("1", "Users")
    );
}

#[test]
fn qbittorrent_shows_its_speeds_never_its_address() {
    // Recorded from the real qBittorrent (2026-11-20); its public address replaced.
    let integration = built_in("qbittorrent").unwrap();
    let read = integration
        .reads
        .iter()
        .find(|read| read.path == "/api/v2/transfer/info")
        .unwrap();
    let idle = recorded("qbittorrent-transfer.json");
    let lines = lines_from(&integration, read, &idle, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("0 B/s", "Download speed · Up 0 B/s")
    );
    let busy = serde_json::json!({"dl_info_speed": 13_002_342, "up_info_speed": 524_288,
        "last_external_address_v4": "192.0.2.10"});
    let lines = lines_from(&integration, read, &busy, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("12.4 MB/s", "Download speed · Up 512 KB/s")
    );
    assert!(
        lines
            .iter()
            .all(|line| !line.sub.contains("192.0.2") && !line.main.contains("192.0.2"))
    );
}

#[test]
fn qbittorrent_downloads_carry_cells_for_the_table_and_a_total() {
    let integration = built_in("qbittorrent").unwrap();
    let view = &integration.views["downloads"];
    let torrents = serde_json::json!([
        {"name": "ubuntu.iso", "state": "downloading", "dlspeed": 1_048_576, "upspeed": 0,
         "eta": 120, "size": 4_000_000_000_u64, "completed": 1_000_000_000_u64},
        {"name": "done.iso", "state": "uploading", "dlspeed": 0, "upspeed": 2048,
         "eta": 8_640_000, "size": 100, "completed": 100}
    ]);
    let lines = lines_from(&integration, &view[0], &torrents, RECORDED_AT).unwrap();
    let cells = |line: &bottleship::widgets::Line| -> Vec<(String, String)> {
        line.cells
            .iter()
            .map(|cell| (cell.label.clone(), cell.text.clone()))
            .collect()
    };
    assert_eq!(lines[0].main, "ubuntu.iso");
    let first = cells(&lines[0]);
    assert_eq!(first[0], ("State".into(), "Downloading".into()));
    assert_eq!(first[1], ("Down".into(), "1.0 MB/s".into()), "{first:?}");
    assert_eq!(first[3], ("Left".into(), "2 min".into()), "{first:?}");
    // Finished: qBittorrent's "no estimate" (100 days) shows nothing.
    assert_eq!(cells(&lines[1])[3], ("Left".into(), String::new()));
    assert!(lines.iter().all(|line| !line.total));
    // The total, from the transfer read.
    let total = lines_from(
        &integration,
        &view[1],
        &recorded("qbittorrent-transfer.json"),
        RECORDED_AT,
    )
    .unwrap();
    assert!(total[0].total);
    assert_eq!(total[0].main, "All");
    assert_eq!(cells(&total[0])[0], ("Down".into(), "0 B/s".into()));
}

#[test]
fn nzbget_downloads_carry_cells_and_its_status_is_the_total() {
    let integration = built_in("nzbget").unwrap();
    let view = &integration.views["downloads"];
    let cells = |line: &bottleship::widgets::Line| -> Vec<(String, String)> {
        line.cells
            .iter()
            .map(|cell| (cell.label.clone(), cell.text.clone()))
            .collect()
    };
    // Recorded from the real NZBGet (2026-11-20): paused, nothing left.
    let status = lines_from(
        &integration,
        &view[0],
        &recorded("nzbget-status.json"),
        RECORDED_AT,
    )
    .unwrap();
    let total = status.iter().find(|line| line.total).expect("a total");
    assert_eq!(total.main, "All");
    assert_eq!(cells(total)[0], ("Down".into(), "0 B/s".into()));
    // The paused line stays a line, not a total.
    assert!(
        status
            .iter()
            .any(|line| !line.total && line.main == "The whole queue is paused")
    );
    let groups = serde_json::json!({"result": [
        {"NZBName": "Some.Show.S01E01", "Status": "DOWNLOADING", "FileSizeMB": 2048,
         "DownloadedSizeMB": 512, "RemainingSizeMB": 1536}
    ]});
    let rows = lines_from(&integration, &view[1], &groups, RECORDED_AT).unwrap();
    assert_eq!(rows[0].main, "Some.Show.S01E01");
    let row = cells(&rows[0]);
    assert_eq!(row[0].0, "State");
    assert_eq!(row[1], ("Left".into(), "1.5 GB".into()), "{row:?}");
    assert_eq!(row[2], ("Size".into(), "2.0 GB".into()), "{row:?}");
}

#[test]
fn jellyfin_library_counts_are_big_numbers_and_empty_libraries_are_left_out() {
    let integration = built_in("jellyfin").unwrap();
    let view = &integration.views["library"];
    let counts = serde_json::json!({"MovieCount": 9331, "SeriesCount": 2698,
        "EpisodeCount": 107_130, "SongCount": 0, "BookCount": 12});
    let lines = lines_from(&integration, &view[0], &counts, RECORDED_AT).unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("9,331", "Movies"),
            ("2,698", "Series"),
            ("107,130", "Episodes")
        ]
    );
    assert!(
        lines
            .iter()
            .all(|line| line.look == bottleship::widgets::Look::Number)
    );
}

#[test]
fn nzbget_shows_speed_and_whats_left() {
    let integration = built_in("nzbget").unwrap();
    // Recorded from the real NZBGet (2026-11-20): idle and paused.
    let idle = recorded("nzbget-status.json");
    let lines = lines_from(&integration, &integration.reads[0], &idle, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("0 B/s", "Download speed · Paused")
    );
    let busy = serde_json::json!({"version": "1.1", "result": {"DownloadRate": 31_457_280,
        "RemainingSizeMB": 4_710, "DownloadPaused": false}});
    let lines = lines_from(&integration, &integration.reads[0], &busy, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("30.0 MB/s", "Download speed · 4.6 GB left")
    );
    // NZBGet's error answer (no result) isn't an idle downloader.
    let error = serde_json::json!({"version": "1.1", "error": {"name": "JsonRpcError", "code": 1}});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
}

#[test]
fn immich_shows_its_library_and_storage() {
    // Recorded from the real Immich 3.4 (2026-11-20) with two photos; the user's name replaced.
    let integration = built_in("immich").unwrap();
    let statistics = recorded("immich-statistics.json");
    let lines = lines_from(
        &integration,
        &integration.reads[0],
        &statistics,
        RECORDED_AT,
    )
    .unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("2", "Photos · 138 B used")
    );
    let storage = recorded("immich-storage.json");
    let lines = lines_from(&integration, &integration.reads[1], &storage, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "Storage");
    assert!(lines[0].sub.ends_with("free of 197 GB"), "{}", lines[0].sub);
    // An error answer isn't an empty library.
    let error = serde_json::json!({"message": "Missing required permission", "statusCode": 403});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
}

#[test]
fn nextcloud_shows_free_space_and_who_was_active() {
    // Recorded from the real Nextcloud 34 (2026-11-20).
    for key in ["nextcloud", "nextcloud-info"] {
        let integration = built_in(key).unwrap();
        let info = recorded("nextcloud-serverinfo.json");
        let lines = lines_from(&integration, &integration.reads[0], &info, RECORDED_AT).unwrap();
        assert_eq!(lines[0].sub, "Free", "{key}");
        assert!(lines[0].main.ends_with(" GB"), "{key}: {}", lines[0].main);
        assert_eq!(
            (lines[1].main.as_str(), lines[1].sub.as_str()),
            ("1", "Active today · Accounts: 1")
        );
        // OCS says "not allowed" inside a 200: that's an error, not an empty server.
        let refused = serde_json::json!({"ocs": {"meta": {"status": "failure", "statuscode": 997,
            "message": "Current user is not logged in"}, "data": []}});
        assert!(lines_from(&integration, &integration.reads[0], &refused, RECORDED_AT).is_err());
    }
    // The admin-password one sends OCS-APIRequest; the token one needs no admin password.
    assert_eq!(built_in("nextcloud").unwrap().headers.len(), 1);
    assert!(built_in("nextcloud-info").unwrap().headers.is_empty());
}

#[test]
fn peertube_shows_its_videos_and_accounts() {
    // Recorded from the real PeerTube (2026-11-20): a new instance with its admin.
    let integration = built_in("peertube").unwrap();
    let stats = recorded("peertube-stats.json");
    let lines = lines_from(&integration, &integration.reads[0], &stats, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("0", "Videos")
    );
    assert_eq!(
        (lines[1].main.as_str(), lines[1].sub.as_str()),
        ("1", "Accounts")
    );
    let busy = serde_json::json!({"totalLocalVideos": 1200, "totalLocalVideoViews": 45_678,
        "totalLocalVideoFilesSize": 805_306_368_000u64, "totalUsers": 14, "totalDailyActiveUsers": 3});
    let lines = lines_from(&integration, &integration.reads[0], &busy, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "1,200");
    assert_eq!(lines[0].sub, "Videos · 45,678 views · 750 GB");
    assert_eq!(lines[1].sub, "Accounts · 3 active today");
}

#[test]
fn invoice_ninja_shows_whats_owed_in_each_currency() {
    // Recorded from the real Invoice Ninja 5 (2026-11-20): one $120 invoice, $50 paid.
    let integration = built_in("invoiceninja").unwrap();
    assert!(integration.private);
    let totals = recorded("invoiceninja-totals.json");
    let lines = lines_from(&integration, &integration.reads[0], &totals, RECORDED_AT).unwrap();
    // One line for USD; the all-currency block (no code) and the dates aren't lines.
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("$70.00", "Owed · 1 unpaid · $50.00 paid in all")
    );
    // Two currencies: two lines, each in its own money.
    let two = serde_json::json!({"currencies": {"1": "USD", "3": "EUR"},
        "1": {"outstanding": {"amount": "70.0", "outstanding_count": 1, "code": "USD"}, "revenue": {"paid_to_date": "50", "code": "USD"}},
        "3": {"outstanding": {"amount": "1240.5", "outstanding_count": 2, "code": "EUR"}, "revenue": {"paid_to_date": "0", "code": "EUR"}},
        "999": {"outstanding": {"amount": "1310.5"}}});
    let lines = lines_from(&integration, &integration.reads[0], &two, RECORDED_AT).unwrap();
    let mains: Vec<&str> = lines.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(mains, vec!["$70.00", "€1,240.50"]);
}

// ----- step 49a: Prometheus metrics, picked by label ------------------------------

/// Caddy's /metrics, cut down to the lines a tile reads (the format of Caddy
/// 2.10's own answer).
const CADDY_METRICS: &str = r#"# HELP caddy_http_requests_total Counter of HTTP(S) requests made.
# TYPE caddy_http_requests_total counter
caddy_http_requests_total{handler="reverse_proxy",server="srv0"} 1520
caddy_http_requests_total{handler="file_server",server="srv0"} 211
# HELP caddy_http_request_duration_seconds Histogram of round-trip request durations.
# TYPE caddy_http_request_duration_seconds histogram
caddy_http_request_duration_seconds_count{code="200",handler="reverse_proxy",method="GET",server="srv0"} 1490
caddy_http_request_duration_seconds_count{code="502",handler="reverse_proxy",method="GET",server="srv0"} 21
caddy_http_request_duration_seconds_count{code="503",handler="reverse_proxy",method="GET",server="srv0"} 9
caddy_http_request_duration_seconds_count{code="404",handler="file_server",method="GET",server="srv0"} 211
process_resident_memory_bytes 4.2856448e+07
"#;

#[test]
fn metrics_are_read_and_picked_by_label() {
    let file = r#"{
      "format": 1, "key": "caddymetrics", "name": "Caddy metrics", "version": "1.0.0",
      "needs_key": false,
      "reads": [
        { "path": "/metrics", "reader": "metrics", "rows": "caddy_http_requests_total",
          "summary": true, "sums": { "all": "value" },
          "lines": [{ "main": ["requests"], "look": "number", "detail": ["requests_label"] }] },
        { "path": "/metrics", "reader": "metrics",
          "rows": "caddy_http_request_duration_seconds_count",
          "match": { "labels.code": "5*", "labels.handler": "reverse_proxy" },
          "summary": true, "sums": { "failed": "value" },
          "lines": [{ "main": ["failed"], "look": "number", "detail": ["failed_label"] }] },
        { "path": "/metrics", "reader": "metrics", "rows": "process_resident_memory_bytes",
          "lines": [{ "main": ["memory"] }] }
      ],
      "words": { "requests": "{all|count|grouped}", "requests_label": "Requests",
                 "failed": "{failed|count}", "failed_label": "Server errors",
                 "memory": "{value|size} in memory" }
    }"#;
    let integration = bottleship::integrations::read(file.as_bytes()).unwrap();
    let answer = bottleship::integrations::readers::read(
        bottleship::integrations::Reader::Metrics,
        CADDY_METRICS,
    )
    .unwrap();
    let lines: Vec<_> = integration
        .reads
        .iter()
        .flat_map(|read| lines_from(&integration, read, &answer, 0).unwrap())
        .collect();
    assert_eq!(lines[0].main, "1,731");
    // 502 and 503 from the proxy, not the file server's 404 or the 200s.
    assert_eq!(lines[1].main, "30");
    assert_eq!(lines[1].sub, "Server errors");
    assert_eq!(lines[2].main, "40.9 MB in memory");

    // A match needs rows, fair paths, one * at most and only at the end.
    for bad in [
        r#""match": {"labels.code": "5*"}"#,
        r#""rows": "t", "match": {"labels..code": "5"}"#,
        r#""rows": "t", "match": {"labels.code": "5**"}"#,
        r#""rows": "t", "match": {"labels.code": "*5"}"#,
    ] {
        let file = format!(
            r#"{{"format": 1, "key": "matching", "name": "Matching", "version": "1.0.0", "needs_key": false,
               "reads": [{{"path": "/q", {bad}, "lines": [{{"main": ["x"]}}]}}],
               "words": {{"x": "{{value}}"}}}}"#
        );
        assert!(
            bottleship::integrations::read(file.as_bytes()).is_err(),
            "{bad}"
        );
    }
}

// ----- step 45d: accounts sections (checked live against each app) -------------

#[test]
fn account_sections_read_and_make_ordinary_users() {
    for key in [
        "immich",
        "nextcloud",
        "komga",
        "peertube",
        "audiobookshelf",
        "seerr",
        "vaultwarden",
        "synapse",
        "tuwunel",
    ] {
        let integration = built_in(key).unwrap();
        let accounts = integration
            .accounts
            .as_ref()
            .unwrap_or_else(|| panic!("{key}"));
        let create = accounts.create.body.clone().unwrap_or_default();
        // Never an admin, never a role above a plain user.
        assert!(
            !create.contains("\"admin\":true") && !create.contains("ADMIN"),
            "{key}"
        );
        // Removing keeps what people stored, except where there's nothing to keep.
        let lock = accounts.remove.style == bottleship::integrations::RemoveStyle::Lock;
        assert_eq!(
            lock,
            !matches!(key, "komga" | "audiobookshelf" | "seerr"),
            "{key}"
        );
    }
    assert!(built_in("immich").unwrap().accounts.unwrap().needs_email);
    assert!(built_in("komga").unwrap().accounts.unwrap().needs_email);
    assert!(built_in("seerr").unwrap().accounts.unwrap().needs_email);
    assert!(
        built_in("vaultwarden")
            .unwrap()
            .accounts
            .unwrap()
            .confirmed_email_only
    );
    // Audiobookshelf makes "PROBE" beside "probe": Bottleship asks its list first.
    assert!(
        built_in("audiobookshelf")
            .unwrap()
            .accounts
            .unwrap()
            .create
            .unique
            .is_some()
    );
    // Synapse's PUT also changes existing users: it's checked first, and sends no email.
    let synapse = built_in("synapse").unwrap().accounts.unwrap();
    assert!(synapse.create.absent.is_some());
    assert!(!synapse.create.body.unwrap().contains("email"));
    // Tuwunel's PUT changes existing users and answers 200 either way, so it is
    // never used: the ordinary registration refuses a taken name by itself.
    let tuwunel = built_in("tuwunel").unwrap().accounts.unwrap();
    assert_eq!(tuwunel.create.method, "POST");
    assert!(tuwunel.create.once.is_some() && tuwunel.create.taken.is_some());
    assert!(
        tuwunel
            .create
            .body
            .unwrap()
            .contains("\"inhibit_login\": true")
    );
    // PeerTube's tile signs in with nothing; making accounts signs in as an admin.
    let peertube = built_in("peertube").unwrap();
    assert!(!peertube.needs_key && peertube.accounts.unwrap().sign_in.is_some());
}

// ----- step 45g: Bazarr and AdGuard Home moved to the library ----------------

#[tokio::test]
async fn moved_integrations_stay_for_installs_that_use_them() {
    use bottleship::integrations::registry::{Source, available};
    assert!(
        built_in("bazarr").is_none()
            && built_in("adguardhome").is_none()
            && built_in("transmission").is_none()
    );
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth =
        bottleship::auth::Auth::new(db.clone(), bottleship::auth::SecretKey::random().unwrap());
    // A Bazarr connection from before the upgrade: Bazarr is kept, switched on,
    // and AdGuard Home (unused) isn't.
    db.call(|db| {
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Bazarr', 'bazarr', 'http://127.0.0.1:6767', 1)",
            [],
        )
    })
    .await
    .unwrap();
    assert_eq!(
        auth.keep_moved_integrations(2).await.unwrap(),
        vec!["bazarr".to_string()]
    );
    let found = db.read(available).await.unwrap();
    let bazarr = found
        .iter()
        .find(|item| item.integration.key == "bazarr")
        .unwrap();
    assert_eq!(bazarr.source, Source::Plugin("bazarr".into()));
    assert!(bazarr.on);
    assert!(
        found
            .iter()
            .all(|item| item.integration.key != "adguardhome")
    );
    // Only once, even after the admin removes it.
    assert!(auth.keep_moved_integrations(3).await.unwrap().is_empty());
    db.call(|db| db.execute("DELETE FROM plugins WHERE key = 'bazarr'", []))
        .await
        .unwrap();
    assert!(auth.keep_moved_integrations(4).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_moved_integration_switched_off_or_brought_by_a_plugin_is_respected() {
    use bottleship::integrations::registry::{Source, available};
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth =
        bottleship::auth::Auth::new(db.clone(), bottleship::auth::SecretKey::random().unwrap());
    // An admin's own plugin already brings Bazarr's file under another name.
    let manifest =
        br#"{"format":1,"interface":1,"key":"arr-pack","name":"Arr pack","version":"1.0.0"}"#
            .to_vec();
    let bazarr = std::fs::read(format!(
        "{}/library/bazarr/integrations/bazarr.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    auth.install_plugin_files(
        vec![
            ("plugin.json".to_string(), manifest.clone()),
            ("integrations/bazarr.json".to_string(), bazarr.clone()),
        ],
        1,
    )
    .await
    .unwrap()
    .unwrap();
    // AdGuard Home was switched off as a built-in.
    db.call(|db| {
        db.execute_batch(
            "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Bazarr', 'bazarr', 'http://127.0.0.1:6767', 1);
             INSERT INTO app_connections (name, kind, address, created_at) VALUES ('AdGuard', 'adguardhome', 'http://127.0.0.1:3000', 1);
             INSERT INTO integration_switches (key, on_, changed_at) VALUES ('adguardhome', 0, 1);
             UPDATE plugins SET enabled = 1 WHERE key = 'arr-pack';",
        )
    })
    .await
    .unwrap();
    assert_eq!(
        auth.keep_moved_integrations(2).await.unwrap(),
        vec!["adguardhome".to_string()],
        "Bazarr stays the admin's own"
    );
    // Installed, switched off as the built-in was (so not offered until switched on).
    let off: bool = db
        .read(|db| {
            db.query_row(
                "SELECT enabled FROM plugins WHERE key = 'adguardhome'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    let found = db.read(available).await.unwrap();
    assert!(
        found
            .iter()
            .all(|item| item.integration.key != "adguardhome")
    );
    let bazarr = found
        .iter()
        .find(|item| item.integration.key == "bazarr")
        .unwrap();
    assert_eq!(bazarr.source, Source::Plugin("arr-pack".into()));
    assert!(!off, "switched off as the built-in was");
}

fn recorded_text(name: &str) -> String {
    let path = format!(
        "{}/tests/data/integrations/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

/// 2026-11-20 13:00 UTC, when the step 45e answers were recorded.
const RECORDED_45E: i64 = 1_795_179_600;

#[test]
fn a_news_feed_shows_its_newest_five_titles_with_their_times() {
    use bottleship::integrations::{Reader, readers};
    use bottleship::widgets::Look;
    let integration = built_in("rss").unwrap();
    let read = &integration.reads[0];
    // Reads the connection's address itself, at most every 15 minutes.
    assert_eq!(read.path, "");
    assert_eq!(integration.every, Some(900));
    // Recorded from Hacker News's RSS 2.0 feed (2026-11-20), trimmed to 7
    // items. It is ranked, not dated in order: the tile shows the newest.
    let rss = readers::read(Reader::Rss, &recorded_text("rss-hackernews.xml")).unwrap();
    let lines = lines_from(&integration, read, &rss, RECORDED_45E).unwrap();
    assert_eq!(lines.len(), 5);
    assert!(lines.windows(2).all(|two| two[0].at >= two[1].at));
    assert!(lines.iter().all(|line| line.look == Look::Past));
    // Hacker News's summary is one link, "Comments": its words, not its HTML.
    assert!(lines.iter().all(|line| line.sub == "Comments"));
    let newest = rss
        .as_array()
        .unwrap()
        .iter()
        .max_by_key(|row| row["published"].as_str().unwrap().to_string())
        .unwrap();
    assert_eq!(lines[0].main, newest["title"].as_str().unwrap());
    // Shown even though every item is in the past (news is).
    let shown = bottleship::widgets::showing(&lines, 2, RECORDED_45E + 86_400);
    assert_eq!(shown.len(), 5);
    // Recorded from the Rust blog's Atom feed (2026-11-20), trimmed to 6.
    let atom = readers::read(Reader::Rss, &recorded_text("atom-rust-blog.xml")).unwrap();
    let lines = lines_from(&integration, read, &atom, RECORDED_45E).unwrap();
    let titles: Vec<&str> = lines.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(titles.len(), 5);
    assert_eq!(titles[0], "Enabling the parallel frontend on nightly");
    assert_eq!(titles[1], "Announcing Rust 1.100.0");
    // Titles are plain text, even when they look like markup; an item
    // without a title or a date makes no line.
    let odd: Value = serde_json::json!([
        {"title": "<b>Bold</b> & co", "link": "javascript:alert(1)", "published": "2026-11-19T10:00:00Z", "summary": ""},
        {"title": "Two", "link": "https://a/", "published": "2026-11-18T10:00:00Z", "summary": "The ferry runs again."},
        {"title": "", "link": "https://a/", "published": "2026-11-19T11:00:00Z", "summary": ""},
        {"title": "No date", "link": "https://a/", "published": "", "summary": ""}
    ]);
    let lines = lines_from(&integration, read, &odd, RECORDED_45E).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].main, "<b>Bold</b> & co");
    assert_eq!(lines[0].sub, "");
    assert_eq!(lines[1].sub, "The ferry runs again.");
}

#[test]
fn the_weather_shows_now_today_and_the_chance_of_rain() {
    let integration = built_in("weather").unwrap();
    assert!(integration.key_is_place());
    assert!(integration.needs_key);
    // Every 10 minutes, as the item says and as Homarr reads it (#116).
    assert_eq!(integration.every, Some(600));
    let read = &integration.reads[0];
    // Recorded from Open-Meteo (2026-11-20), Berlin rounded to 52.5,13.4.
    let berlin = recorded("weather-celsius.json");
    let lines = lines_from(&integration, read, &berlin, RECORDED_45E).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("☁️ 5.1 °C", "☁️ Overcast · feels like 1.9 °C")
    );
    assert_eq!(
        (lines[1].main.as_str(), lines[1].sub.as_str()),
        ("High 5.5 °C, low 1.4 °C", "95% chance of rain")
    );
    // New York in Fahrenheit, asked for less: what's missing drops out.
    let new_york = recorded("weather-fahrenheit.json");
    let lines = lines_from(&integration, read, &new_york, RECORDED_45E).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("☀️ 42.2 °F", "☀️ Clear sky")
    );
    assert_eq!(lines.len(), 1, "no low, so no 'today' line");
    // Below zero, a code not on the list, and hostile answers.
    let cold = serde_json::json!({"current": {"temperature_2m": -0.4, "weather_code": 99, "apparent_temperature": -7.6},
        "current_units": {"temperature_2m": "°C", "apparent_temperature": "°C"}});
    let lines = lines_from(&integration, read, &cold, RECORDED_45E).unwrap();
    assert_eq!(lines[0].main, "⛈️ -0.4 °C");
    assert_eq!(
        lines[0].sub,
        "⛈️ Thunderstorm with heavy hail · feels like -7.6 °C"
    );
    let odd = serde_json::json!({"current": {"temperature_2m": 3.0, "weather_code": 42},
        "current_units": {"temperature_2m": "°C"}});
    let lines = lines_from(&integration, read, &odd, RECORDED_45E).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("3.0 °C", "")
    );
    for hostile in [
        serde_json::json!({"current": {"temperature_2m": "warm"}, "current_units": {"temperature_2m": "°C"}}),
        serde_json::json!({"current": {"temperature_2m": 1e300}, "current_units": {"temperature_2m": "°C"}}),
        serde_json::json!({"error": true, "reason": "Latitude must be in range of -90 to 90°."}),
    ] {
        assert!(
            lines_from(&integration, read, &hostile, RECORDED_45E).is_err(),
            "{hostile}"
        );
    }
}

#[test]
fn a_place_is_kept_rounded_to_one_decimal() {
    use bottleship::integrations::{place, place_kept};
    assert_eq!(place_kept("52.5200, 13.4050").as_deref(), Some("52.5,13.4"));
    assert_eq!(
        place_kept("40.7128,-74.0060,f").as_deref(),
        Some("40.7,-74.0,F")
    );
    assert_eq!(place_kept("-0.04,0.04,C").as_deref(), Some("0.0,0.0"));
    assert_eq!(place_kept("90,180").as_deref(), Some("90.0,180.0"));
    assert_eq!(
        place("51.47,-0.46"),
        Some(("51.5".into(), "-0.5".into(), false))
    );
    for bad in [
        "", "Berlin", "52.5", "91,0", "0,181", "NaN,0", "inf,0", "1,2,K", "1,2,F,x", "1;2",
    ] {
        assert_eq!(place(bad), None, "{bad}");
    }
}

// ----- step 45h: Grimoire and Logchef (f146) ------------------------------------

#[test]
fn grimoire_counts_bookmarks_and_lists_the_newest() {
    // Recorded from the real Grimoire 1.4.0 (2026-11-20): four bookmarks, one
    // for later, none read yet. Its reads need no key.
    let integration = built_in("grimoire").unwrap();
    assert!(!integration.needs_key);
    assert!(integration.private);
    let counts = recorded("grimoire-aggregates.json");
    let lines = lines_from(&integration, &integration.reads[0], &counts, RECORDED_AT).unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![("4", "Bookmarks"), ("4", "Unread"), ("1", "Read later")]
    );
    let newest = recorded("grimoire-newest.json");
    let lines = lines_from(&integration, &integration.reads[1], &newest, RECORDED_AT).unwrap();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("Example Domain", "example.com")
    );
    // No moment: a tile hides lines whose moment has passed.
    assert!(lines.iter().all(|line| line.at.is_none()));
    // A bookmark not fetched yet has no title: its address stands in.
    let fresh = serde_json::json!({"data": [{"url": "https://example.org/a", "domain": "example.org", "title": null}]});
    let lines = lines_from(&integration, &integration.reads[1], &fresh, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "https://example.org/a");
    // An error answer isn't "0 bookmarks".
    let error = serde_json::json!({"type": "about:blank", "status": 401, "title": "Unauthorized"});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
}

#[test]
fn logchef_counts_and_lists_only_alerts_firing_now() {
    // Recorded from the real Logchef 2.7.0 (2026-11-20) with a token that has
    // only `alerts:read`: two firing, one of them paused, and one resolved.
    let integration = built_in("logchef").unwrap();
    // Alert names are the operator's security watch: admins only.
    assert!(integration.private);
    let alerts = recorded("logchef-alerts.json");
    let lines = lines_from(&integration, &integration.reads[0], &alerts, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("1", "Alerts firing")
    );
    // Every alert the token can see, so "0 firing" from a token that sees
    // none (a service account in no team gets `[]`) reads "0 set up".
    let lines = lines_from(&integration, &integration.reads[1], &alerts, RECORDED_AT).unwrap();
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("3", "Alerts set up")
    );
    let lines = lines_from(&integration, &integration.reads[2], &alerts, RECORDED_AT).unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(shown, vec![("Errors in syslog", "Critical")]);
    // Nothing firing is a calm 0, not an empty tile.
    let calm = serde_json::json!({"status": "success", "data": []});
    let lines = lines_from(&integration, &integration.reads[0], &calm, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "0");
    let lines = lines_from(&integration, &integration.reads[1], &calm, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "0");
    // Logchef's error answer isn't "0 alerts".
    let error = serde_json::json!({"status": "error", "message": "Invalid or expired token"});
    assert!(lines_from(&integration, &integration.reads[0], &error, RECORDED_AT).is_err());
    assert!(lines_from(&integration, &integration.reads[1], &error, RECORDED_AT).is_err());
}

#[test]
fn a_row_filter_needs_rows_and_good_templates() {
    let file = |read: &str| {
        format!(
            r#"{{"format": 1, "key": "x", "name": "X", "version": "1", "sign_in": {{"style": "none"}},
            "reads": [{read}], "words": {{"n": "{{count}}"}}, "actions": []}}"#
        )
    };
    let good = file(
        r#"{"path": "/a", "rows": "", "only": ["{on|true}"], "summary": true, "lines": [{"main": ["n"]}]}"#,
    );
    assert!(bottleship::integrations::read(good.as_bytes()).is_ok());
    let no_rows = file(r#"{"path": "/a", "only": ["{on|true}"], "lines": [{"main": ["n"]}]}"#);
    assert!(bottleship::integrations::read(no_rows.as_bytes()).is_err());
    let bad = file(
        r#"{"path": "/a", "rows": "", "only": ["{on|nonsense}"], "lines": [{"main": ["n"]}]}"#,
    );
    assert!(bottleship::integrations::read(bad.as_bytes()).is_err());
    // At most eight templates.
    let templates = |count: usize| vec![r#""{on|true}""#; count].join(", ");
    let eight = file(&format!(
        r#"{{"path": "/a", "rows": "", "only": [{}], "lines": [{{"main": ["n"]}}]}}"#,
        templates(8)
    ));
    assert!(bottleship::integrations::read(eight.as_bytes()).is_ok());
    let nine = file(&format!(
        r#"{{"path": "/a", "rows": "", "only": [{}], "lines": [{{"main": ["n"]}}]}}"#,
        templates(9)
    ));
    assert!(bottleship::integrations::read(nine.as_bytes()).is_err());
}

/// Pi-hole 6's device table (step 52, f150): names, addresses and makers,
/// without a router integration. Shaped like `/api/network/devices`.
#[test]
fn pihole_devices_come_with_names_addresses_and_makers() {
    use bottleship::integrations::devices_from;
    let integration = built_in("pihole").unwrap();
    let read = integration
        .reads
        .iter()
        .find(|read| read.devices.is_some())
        .expect("a devices read");
    let answer: Value = serde_json::from_str(
        r#"{"devices": [
            {"id": 1, "hwaddr": "b8:27:eb:12:34:56", "interface": "eth0",
             "firstSeen": 1794900000, "lastQuery": 1794985000, "numQueries": 585,
             "macVendor": "Raspberry Pi Trading Ltd",
             "ips": [{"ip": "192.168.104.5", "name": "octopi.lan", "lastSeen": 1794985000,
                      "nameUpdated": 1794985000},
                     {"ip": "fd00::5", "name": null, "lastSeen": 1794985000, "nameUpdated": 0}]},
            {"id": 2, "hwaddr": "ip-192.168.104.77", "interface": "eth0", "firstSeen": 1794900000,
             "lastQuery": 0, "numQueries": 3, "macVendor": "",
             "ips": [{"ip": "192.168.104.77", "name": null}]},
            {"id": 3, "hwaddr": "00:00:00:00:00:00", "macVendor": "", "ips": []},
            {"id": 4, "hwaddr": "02:00:00:00:00:44", "macVendor": "",
             "ips": [{"ip": "fd00::44", "name": null}, {"ip": "fd00::45", "name": "  "},
                     {"ip": "192.168.104.44", "name": "tv.lan"}]}
        ], "took": 0.003}"#,
    )
    .unwrap();
    let found = devices_from(read, &answer).unwrap();
    assert_eq!(
        found.len(),
        2,
        "stand-ins and the all-zero address aren't devices"
    );
    // Pi-hole sorts addresses by last seen: the first good name of any of
    // them is the device's, so an unnamed address first doesn't hide it.
    assert_eq!(found[1].name.as_deref(), Some("tv.lan"));
    assert_eq!(found[0].name.as_deref(), Some("octopi.lan"));
    assert_eq!(found[0].maker.as_deref(), Some("Raspberry Pi Trading Ltd"));
    assert_eq!(found[0].ips.len(), 2);
    // The tile's lines are what they were: the device read makes none.
    let summary = recorded("pihole.json");
    assert_eq!(
        engine("pihole", &summary, RECORDED_AT),
        before::pihole_lines(&summary).unwrap()
    );
}

/// Pi-hole 6's DHCP leases (step 52d, f150), shaped like `/api/dhcp/leases`
/// as Pi-hole FTL 6.9 answers it: host names and addresses, `*` for none.
#[test]
fn pihole_leases_come_with_host_names_and_addresses() {
    use bottleship::integrations::devices_from;
    let integration = built_in("pihole").unwrap();
    let read = integration
        .reads
        .iter()
        .find(|read| read.path == "/api/dhcp/leases")
        .expect("a leases read");
    assert!(read.lines.is_empty(), "leases put nothing on the tile");
    let answer: Value = serde_json::from_str(
        r#"{"leases": [
            {"expires": 1795326542, "hwaddr": "02:52:dd:00:00:01", "ip": "192.168.104.10",
             "name": "lease-laptop", "clientid": "01:02:52:dd:00:00:01"},
            {"expires": 0, "hwaddr": "02:52:DD:00:00:03", "ip": "192.168.104.12",
             "name": "*", "clientid": "*"},
            {"expires": 1795326542, "hwaddr": "*", "ip": "192.168.104.13", "name": "x"}
        ], "took": 0.0001}"#,
    )
    .unwrap();
    let found = devices_from(read, &answer).unwrap();
    assert_eq!(
        found.len(),
        2,
        "a lease without a hardware address is left out"
    );
    // Hostile host names (anyone on the network can ask for a lease):
    // control characters become spaces, long names are cut, a padded `*`
    // is still no name, markup stays text for the page to escape.
    let hostile: Value = serde_json::json!({"leases": [
        {"hwaddr": "02:52:dd:00:00:10", "ip": "192.168.104.20", "name": "evil\u{7}\nname"},
        {"hwaddr": "02:52:dd:00:00:11", "ip": "192.168.104.21", "name": "a".repeat(200)},
        {"hwaddr": "02:52:dd:00:00:12", "ip": "192.168.104.22", "name": " * "},
        {"hwaddr": "02:52:dd:00:00:13", "ip": "not an address", "name": "\u{202e}<b>x</b>"}
    ]});
    let found_hostile = devices_from(read, &hostile).unwrap();
    let names: Vec<Option<&str>> = found_hostile.iter().map(|d| d.name.as_deref()).collect();
    assert_eq!(names[0], Some("evil  name"));
    assert_eq!(names[1].map(|n| n.chars().count()), Some(64));
    assert_eq!(names[2], None);
    assert_eq!(names[3], Some("<b>x</b>"));
    assert!(found_hostile[3].ips.is_empty());
    assert_eq!(found[0].mac, "02:52:dd:00:00:01");
    assert_eq!(found[0].name.as_deref(), Some("lease-laptop"));
    assert_eq!(
        found[0].ips,
        ["192.168.104.10".parse::<std::net::IpAddr>().unwrap()]
    );
    assert_eq!(found[1].mac, "02:52:dd:00:00:03");
    assert_eq!(found[1].name, None, "dnsmasq's `*` is no name");
    // DHCP off: Pi-hole answers an empty list, which is no devices and no error.
    let off: Value = serde_json::from_str(r#"{"leases": [], "took": 0.0001}"#).unwrap();
    assert!(devices_from(read, &off).unwrap().is_empty());
}

/// A pretend Pi-hole 6: sign-in, summary, device table, leases and sign-out.
async fn pretend_pihole(
    leases: &'static str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_pihole_leases("200 OK", leases).await
}

/// [`pretend_pihole`], with the leases answered by `status`.
async fn pretend_pihole_leases(
    status: &'static str,
    leases: &'static str,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    let summary = recorded_text("pihole.json");
    pretend_app(move |request| {
        let signed_in = header(request, "x-ftl-sid") == Some("sidPIHOLE52d0000");
        match (
            request.0.as_str(),
            request.1.split('?').next().unwrap_or(""),
        ) {
            ("POST", "/api/auth") => (
                "200 OK".into(),
                r#"{"session":{"valid":true,"sid":"sidPIHOLE52d0000","validity":300}}"#.into(),
            ),
            ("DELETE", "/api/auth") => ("204 No Content".into(), String::new()),
            (_, _) if !signed_in => ("401 Unauthorized".into(), "{}".into()),
            (_, "/api/stats/summary") => ("200 OK".into(), summary.clone()),
            (_, "/api/network/devices") => (
                "200 OK".into(),
                r#"{"devices": [
                    {"hwaddr": "b8:27:eb:12:34:56", "macVendor": "Raspberry Pi Trading Ltd",
                     "ips": [{"ip": "192.168.104.5", "name": "octopi.lan"}]},
                    {"hwaddr": "02:52:dd:00:00:01", "macVendor": "",
                     "ips": [{"ip": "192.168.104.10", "name": null}]}
                ], "took": 0.001}"#
                    .into(),
            ),
            (_, "/api/dhcp/leases") => (status.into(), leases.into()),
            _ => ("404 Not Found".into(), "{}".into()),
        }
    })
    .await
}

/// The device table and the leases make one device per hardware address:
/// the table's name and maker stay, a lease adds a name the table lacked, a
/// new address, and devices only the leases know (step 52d).
#[tokio::test]
async fn pihole_leases_merge_with_its_device_table() {
    use bottleship::integrations::run_all;
    let integration = built_in("pihole").unwrap();
    let (address, seen) = pretend_pihole(
        r#"{"leases": [
            {"expires": 1795326542, "hwaddr": "B8:27:EB:12:34:56", "ip": "192.168.104.6",
             "name": "octopi", "clientid": "*"},
            {"expires": 1795326542, "hwaddr": "02:52:dd:00:00:01", "ip": "192.168.104.10",
             "name": "lease-laptop", "clientid": "*"},
            {"expires": 1795326542, "hwaddr": "02:52:dd:00:00:02", "ip": "192.168.104.11",
             "name": "lease-phone", "clientid": "*"}
        ], "took": 0.0001}"#,
    )
    .await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("pw"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    let summary = recorded("pihole.json");
    assert_eq!(found.lines, before::pihole_lines(&summary).unwrap());
    let shown: Vec<(&str, Option<&str>, usize)> = found
        .devices
        .iter()
        .map(|d| (d.mac.as_str(), d.name.as_deref(), d.ips.len()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("b8:27:eb:12:34:56", Some("octopi.lan"), 2),
            ("02:52:dd:00:00:01", Some("lease-laptop"), 1),
            ("02:52:dd:00:00:02", Some("lease-phone"), 1),
        ]
    );
    assert_eq!(
        found.devices[0].maker.as_deref(),
        Some("Raspberry Pi Trading Ltd")
    );
    let paths: Vec<String> = seen.lock().unwrap().iter().map(|s| s.1.clone()).collect();
    assert!(paths.iter().any(|path| path == "/api/dhcp/leases"));
    // DHCP off: the same tile and the device table, no error.
    let (address, _) = pretend_pihole(r#"{"leases": [], "took": 0.0001}"#).await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("pw"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(found.lines, before::pihole_lines(&summary).unwrap());
    assert_eq!(found.devices.len(), 2);
    // Leases refused or missing (a proxy filtering /api/dhcp, narrower
    // rights): the read is optional, so the tile and the device table stay.
    for status in [
        "404 Not Found",
        "401 Unauthorized",
        "403 Forbidden",
        "500 Internal Server Error",
    ] {
        let (address, seen) = pretend_pihole_leases(status, "{}").await;
        let found = run_all(
            &integration,
            &target(&address),
            Some("pw"),
            RECORDED_AT,
            None,
        )
        .await
        .unwrap_or_else(|problem| panic!("{status}: {problem:?}"));
        assert_eq!(
            found.lines,
            before::pihole_lines(&summary).unwrap(),
            "{status}"
        );
        assert_eq!(found.devices.len(), 2, "{status}");
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen.last().map(|s| s.0.as_str()),
            Some("DELETE"),
            "still signs out"
        );
    }
}

#[test]
fn an_uploaded_copy_of_the_stalwart_files_is_refused() {
    use bottleship::integrations::read;
    // The two shipped files use JMAP, a domain-id request, a to-do removal,
    // a login and a lock: each only for built-in files (step 45, f132).
    for text in [
        include_str!("../integrations/stalwart.json"),
        include_str!("../integrations/stalwart-lock.json"),
    ] {
        assert!(read(text.as_bytes()).is_err());
    }
    assert!(built_in("stalwart").is_some() && built_in("stalwart-lock").is_some());
}

// ----- step 45i (f155): nine more apps, recorded from the real ones --------------

/// Every read of a built-in file run on one recorded answer (the same answer
/// for each read), as `(main, sub)` pairs.
fn shown(key: &str, answer: &Value) -> Vec<(String, String)> {
    let integration = built_in(key).unwrap();
    integration
        .reads
        .iter()
        .flat_map(|read| lines_from(&integration, read, answer, RECORDED_AT).unwrap())
        .map(|line| (line.main, line.sub))
        .collect()
}

/// One read on its own answer.
fn shown_read(key: &str, index: usize, answer: &Value) -> Vec<(String, String)> {
    let integration = built_in(key).unwrap();
    lines_from(&integration, &integration.reads[index], answer, RECORDED_AT)
        .unwrap()
        .into_iter()
        .map(|line| (line.main, line.sub))
        .collect()
}

/// A list of what came out lately stays on the tile: only what is still to
/// come leaves once its moment has passed.
#[test]
fn a_newest_list_stays_after_an_hour() {
    for (key, moment) in [("freshrss", "published"), ("thingport", "created_at")] {
        let integration = built_in(key).unwrap();
        let item = serde_json::json!({
            "title": "Made up", "name": "Made up", "origin": {"title": "Feed"},
            "published": RECORDED_AT - 86_400, "created_at": "2026-11-01T10:00:00Z",
            "view_count": 5, "print_count": 1
        });
        let read = integration
            .reads
            .iter()
            .find(|read| read.path.contains("limit=5") || read.path.contains("reading-list?n=5"))
            .unwrap();
        let answer = if key == "freshrss" {
            serde_json::json!({ "items": [item] })
        } else {
            serde_json::json!([item])
        };
        let lines = lines_from(&integration, read, &answer, RECORDED_AT).unwrap();
        assert_eq!(lines.len(), 1, "{key}");
        assert!(lines[0].at.is_some(), "{key}: {moment} was not read");
        assert_eq!(
            bottleship::widgets::showing(&lines, 4, RECORDED_AT).len(),
            1,
            "{key}"
        );
    }
}

fn pair(main: &str, sub: &str) -> (String, String) {
    (main.to_string(), sub.to_string())
}

fn metrics_answer(text: &str) -> Value {
    bottleship::integrations::readers::read(bottleship::integrations::Reader::Metrics, text)
        .unwrap()
}

#[test]
fn the_new_apps_are_built_in_and_private_as_decided() {
    for (key, private) in [
        ("warpgate", true),
        ("proxmox", true),
        ("homeassistant", true),
        ("forgejo", false),
        ("matomo", true),
        ("ollama", true),
        ("octoprint", true),
        ("worldmonitor", false),
        ("glances", true),
        ("netdata", true),
        ("prometheus", true),
        ("grafana", true),
    ] {
        let integration = built_in(key).unwrap();
        assert_eq!(integration.private, private, "{key}");
        assert!(bottleship::integrations::private_by_default(key) == private);
    }
    // Health pages: the app's own, where it has one; the front page otherwise.
    for (key, path) in [
        ("warpgate", Some("/@warpgate/api/info")),
        ("homeassistant", Some("/manifest.json")),
        ("forgejo", Some("/api/healthz")),
        ("ollama", Some("/api/version")),
        ("worldmonitor", Some("/api/health?compact=1")),
        ("glances", Some("/status")),
        ("netdata", Some("/api/v1/info")),
        ("prometheus", Some("/-/healthy")),
        ("grafana", Some("/api/health")),
        ("proxmox", None),
        ("matomo", None),
        ("octoprint", None),
    ] {
        let integration = built_in(key).unwrap();
        assert_eq!(
            integration
                .health
                .as_ref()
                .map(|health| health.path.as_str()),
            path,
            "{key}"
        );
    }
    // None of them stores a key that writes: the keys are read-only by
    // construction, and Home Assistant, Ollama, World Monitor, Glances and
    // Netdata take none.
    for key in ["homeassistant", "ollama", "worldmonitor", "netdata"] {
        assert!(!built_in(key).unwrap().needs_key, "{key}");
    }
    // Only Bottleship's own Matomo file may post its key.
    let matomo =
        std::str::from_utf8(include_str!("../integrations/matomo.json").as_bytes()).unwrap();
    assert!(bottleship::integrations::read(matomo.as_bytes()).is_err());
}

#[test]
fn warpgate_counts_only_sessions_with_a_target_and_never_shows_where_from() {
    let sessions = recorded("warpgate-sessions.json");
    assert_eq!(
        shown_read("warpgate", 0, &sessions),
        vec![pair("2", "Connected now")]
    );
    let lines = shown_read("warpgate", 1, &sessions);
    assert_eq!(
        lines,
        vec![pair("alice → nas-ssh", "SSH"), pair("carol → wiki", "HTTP")]
    );
    let everything = format!("{:?}{:?}", shown_read("warpgate", 0, &sessions), lines);
    assert!(!everything.contains("198.51.100"), "{everything}");
    assert!(!everything.contains("bob"), "a session with no target");
    let protection = recorded("warpgate-login-protection.json");
    assert_eq!(
        shown_read("warpgate", 2, &protection),
        vec![
            pair("3", "Failed sign-ins in the last hour"),
            pair("11", "Failed sign-ins today"),
            pair("2", "Addresses blocked"),
        ]
    );
    // Nobody connected and nothing blocked says so plainly.
    let calm = serde_json::json!({"items": [], "total": 0, "offset": 0});
    assert_eq!(
        shown_read("warpgate", 0, &calm),
        vec![pair("0", "Connected now")]
    );
    let calm = serde_json::json!({"blocked_ip_count": 0, "locked_user_count": 0,
        "failed_attempts_last_hour": 0, "failed_attempts_last_24h": 0});
    assert_eq!(
        shown_read("warpgate", 2, &calm),
        vec![
            pair("0", "Failed sign-ins in the last hour"),
            pair("0", "Failed sign-ins today"),
        ]
    );
}

#[test]
fn proxmox_shows_nodes_guests_not_templates_and_storage() {
    let nodes = recorded("proxmox-nodes.json");
    assert_eq!(
        shown_read("proxmox", 0, &nodes),
        vec![pair("pve1", "online")]
    );
    let guests = recorded("proxmox-cluster-resources-type-vm.json");
    // Two guests and a template: the template isn't counted.
    assert_eq!(
        shown_read("proxmox", 1, &guests),
        vec![pair("1", "Guests running")]
    );
    assert_eq!(
        shown_read("proxmox", 2, &guests),
        vec![pair("2", "Guests in all")]
    );
    let storage = recorded("proxmox-cluster-resources-type-storage.json");
    let integration = built_in("proxmox").unwrap();
    let lines = lines_from(&integration, &integration.reads[3], &storage, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "local");
    assert_eq!(lines[0].sub, "5.4 GB used of 23.4 GB");
    assert_eq!(
        lines[0].look,
        bottleship::widgets::Look::Bar {
            value: 5_787_660_288,
            max: 25_149_710_336
        }
    );
    // A storage that isn't there (no size) makes no bar.
    let gone =
        serde_json::json!({"data": [{"storage": "nfs", "node": "pve1", "maxdisk": 0, "disk": 0}]});
    assert!(shown_read("proxmox", 3, &gone).is_empty());
    // The tile asks nothing that needs more than the audit rights.
    let paths = integration.paths().join("\n");
    assert!(!paths.contains("/access"), "{paths}");
}

#[test]
fn proxmox_lists_its_guests_for_workloads_with_node_type_and_status() {
    let guests = recorded("proxmox-cluster-resources-type-vm.json");
    let integration = built_in("proxmox").unwrap();
    let read = &integration.views["workloads"][0];
    let lines = lines_from(&integration, read, &guests, RECORDED_AT).unwrap();
    let found: Vec<(String, Vec<(String, String)>)> = lines
        .iter()
        .map(|line| {
            let cells = line
                .cells
                .iter()
                .map(|cell| (cell.label.clone(), cell.text.clone()))
                .collect();
            (line.main.clone(), cells)
        })
        .collect();
    let cells = |status: &str| {
        vec![
            ("node".to_string(), "pve1".to_string()),
            ("type".to_string(), "qemu".to_string()),
            ("status".to_string(), status.to_string()),
        ]
    };
    // Both guests, the template left out.
    assert_eq!(
        found,
        vec![
            ("demo-vm".to_string(), cells("running")),
            ("web".to_string(), cells("stopped")),
        ]
    );
}

#[test]
fn home_assistant_reads_its_export_without_a_key() {
    let text = recorded_text("homeassistant-metrics.txt");
    let answer = metrics_answer(&text);
    assert_eq!(
        shown("homeassistant", &answer),
        vec![
            pair("5", "Updates waiting"),
            // The light at brightness 0 is off.
            pair("5", "Lights on"),
            pair("0", "Lights not answering"),
        ]
    );
    // A light that stopped answering is counted and named.
    let down = text.replace(
        "homeassistant_entity_available{domain=\"light\",entity=\"light.bed_light\",friendly_name=\"Bed Light\"} 1.0",
        "homeassistant_entity_available{domain=\"light\",entity=\"light.bed_light\",friendly_name=\"Bed Light\"} 0.0",
    );
    let answer = metrics_answer(&down);
    assert_eq!(
        shown("homeassistant", &answer)[2..],
        [
            pair("1", "Lights not answering"),
            pair("Bed Light isn't answering", "")
        ]
    );
    // Only lights and updates are read, even from an unfiltered export: a
    // lock or an alarm that isn't answering never shows.
    let unfiltered = format!(
        "{down}homeassistant_entity_available{{domain=\"lock\",entity=\"lock.front_door\",friendly_name=\"Front door\"}} 0.0\n\
         homeassistant_light_brightness_percent{{domain=\"switch\",entity=\"switch.heater\",friendly_name=\"Heater\"}} 90.0\n"
    );
    let shown_all = format!("{:?}", shown("homeassistant", &metrics_answer(&unfiltered)));
    assert!(!shown_all.contains("Front door"), "{shown_all}");
    assert!(shown_all.contains("(\"5\", \"Lights on\")"), "{shown_all}");
    // Nothing waiting is a calm 0.
    let none = "homeassistant_update_state{domain=\"update\",entity=\"update.a\",friendly_name=\"A\"} 0.0\n";
    assert_eq!(
        shown_read("homeassistant", 0, &metrics_answer(none)),
        vec![pair("0", "Updates waiting")]
    );
}

#[test]
fn forgejo_and_gitea_give_the_same_lines_and_no_version() {
    let forgejo = shown(
        "forgejo",
        &metrics_answer(&recorded_text("forgejo-metrics.txt")),
    );
    let gitea = shown(
        "forgejo",
        &metrics_answer(&recorded_text("gitea-metrics.txt")),
    );
    assert_eq!(forgejo, gitea);
    assert_eq!(
        forgejo,
        vec![
            pair("1", "Repositories"),
            pair("1", "Open issues"),
            pair("1", "Accounts"),
            pair("0", "Organisations"),
        ]
    );
    // Gitea splits accounts by state: the rows are added up.
    let split = "gitea_users{state=\"active\"} 7\ngitea_users{state=\"inactive\"} 2\n";
    assert_eq!(
        shown_read("forgejo", 2, &metrics_answer(split)),
        vec![pair("9", "Accounts")]
    );
    // The version is in the answer, and never on the tile.
    let everything = format!("{forgejo:?}");
    assert!(!everything.contains("17.0.2") && !everything.contains("28.4"));
}

#[test]
fn matomo_shows_visit_counts_per_site_as_matomo_writes_them() {
    let sites = recorded("matomo-multisites.json");
    assert_eq!(
        shown_read("matomo", 0, &sites),
        vec![pair("1", "Visits today · 3 page views")]
    );
    assert_eq!(
        shown_read("matomo", 1, &sites),
        vec![pair("Demo", "1 visits · 100% on yesterday")]
    );
    // Two sites add up.
    let two = serde_json::json!([
        {"label": "A", "idsite": 1, "nb_visits": 1200, "nb_pageviews": 3000, "visits_evolution": "-20%"},
        {"label": "B", "idsite": 2, "nb_visits": 30, "nb_pageviews": 31, "visits_evolution": "0%"}
    ]);
    assert_eq!(
        shown_read("matomo", 0, &two),
        vec![pair("1,230", "Visits today · 3,031 page views")]
    );
    // Nothing leaves a visitor on the tile: only the fields named.
    let integration = built_in("matomo").unwrap();
    let words = serde_json::to_string(&integration.words).unwrap();
    assert!(!words.contains("visitor") && !words.contains("ip"));
}

#[test]
fn ollama_says_what_is_installed_and_what_is_loaded_now() {
    let tags = recorded("ollama-tags.json");
    assert_eq!(
        shown_read("ollama", 0, &tags),
        vec![pair("1", "Models · 258 MB on disk")]
    );
    let loaded = recorded("ollama-ps.json");
    let lines = shown_read("ollama", 1, &loaded);
    assert_eq!(lines, vec![pair("smollm2:135m", "365 MB in memory")]);
    // Nothing loaded makes no line; no models is a plain 0.
    let idle = serde_json::json!({"models": []});
    assert!(shown_read("ollama", 1, &idle).is_empty());
    assert_eq!(
        shown_read("ollama", 0, &idle),
        vec![pair("0", "Models · 0 B on disk")]
    );
}

#[test]
fn octoprint_says_printing_ready_or_offline_and_never_who_prints() {
    let job = recorded("octoprint-job.json");
    let lines = shown("octoprint", &job);
    assert_eq!(lines[0], pair("Printing", ""));
    assert_eq!(lines[1], pair("cube.gcode", "22 min 11 s left"));
    assert!(!format!("{lines:?}").contains("someone"), "job.user");
    let integration = built_in("octoprint").unwrap();
    let bar = lines_from(&integration, &integration.reads[0], &job, RECORDED_AT).unwrap();
    assert_eq!(
        bar[1].look,
        bottleship::widgets::Look::Bar {
            value: 30,
            max: 100
        }
    );
    // Idle, offline or after an error: a word and no bar.
    for (state, word) in [
        ("Operational", "Ready"),
        ("Offline", "Offline"),
        ("Offline after error", "Offline after error"),
    ] {
        let idle = serde_json::json!({"state": state, "job": {"file": {"name": null, "display": null}, "user": null},
            "progress": {"completion": null, "printTimeLeft": null}});
        assert_eq!(shown("octoprint", &idle), vec![pair(word, "")], "{state}");
    }
    // A finished print left at 100% isn't shown as printing.
    let done = serde_json::json!({"state": "Operational", "job": {"file": {"display": "x.gcode"}},
        "progress": {"completion": 100.0, "printTimeLeft": 0}});
    assert_eq!(shown("octoprint", &done), vec![pair("Ready", "")]);
}

#[test]
fn world_monitor_says_how_fresh_its_data_is_and_nothing_of_what_it_lists() {
    let health = recorded("worldmonitor-health.json");
    let lines = shown("worldmonitor", &health);
    assert_eq!(
        lines,
        vec![
            pair("Much data missing", "Data feeds"),
            pair("30 of 426", "Feeds fresh"),
            pair("225", "Feeds stale or empty"),
        ]
    );
    assert!(!format!("{lines:?}").contains("earthquakes"));
    let fresh =
        serde_json::json!({"status": "HEALTHY", "summary": {"total": 10, "ok": 10, "crit": 0}});
    assert_eq!(
        shown("worldmonitor", &fresh),
        vec![
            pair("All data fresh", "Data feeds"),
            pair("10 of 10", "Feeds fresh"),
        ]
    );
    // While it refreshes it answers 503, which the engine reports as an
    // error answer (checked in the live test); a body without a verdict is
    // not a tile.
    let pending = serde_json::json!({"status": "REFRESH_PENDING", "retryAfterSeconds": 3});
    let integration = built_in("worldmonitor").unwrap();
    assert!(lines_from(&integration, &integration.reads[0], &pending, RECORDED_AT).is_err());
}

#[test]
fn glances_bars_need_whole_numbers_so_they_go_through_round() {
    let quick = recorded("glances-quicklook.json");
    let integration = built_in("glances").unwrap();
    let lines = lines_from(&integration, &integration.reads[0], &quick, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "Processor");
    assert_eq!(lines[0].sub, "9%");
    assert_eq!(
        lines[0].look,
        bottleship::widgets::Look::Bar { value: 9, max: 100 }
    );
    // Swap shows only when some is in use.
    let swap_used = recorded("glances-quicklook.json")["swap"].as_f64().unwrap() > 0.0;
    assert_eq!(lines.iter().any(|line| line.main == "Swap"), swap_used);
    let mut no_swap = quick.clone();
    no_swap["swap"] = serde_json::json!(0.0);
    let lines = lines_from(&integration, &integration.reads[0], &no_swap, RECORDED_AT).unwrap();
    assert!(lines.iter().all(|line| line.main != "Swap"));
    let load = recorded("glances-load.json");
    assert_eq!(
        shown_read("glances", 1, &load),
        vec![pair("0.7", "Load · 16 cores")]
    );
    let fs = recorded("glances-fs.json");
    let lines = lines_from(&integration, &integration.reads[2], &fs, RECORDED_AT).unwrap();
    assert_eq!(lines[0].main, "/etc/resolv.conf");
    assert!(lines[0].sub.ends_with(" free"));
    // The same bar written without `round` would drop out (a percentage
    // with a decimal isn't a whole number).
    let mut unrounded = serde_json::to_value(&quick).unwrap();
    unrounded["cpu"] = serde_json::json!(19.5);
    let lines = lines_from(&integration, &integration.reads[0], &unrounded, RECORDED_AT).unwrap();
    assert_eq!(
        lines[0].look,
        bottleship::widgets::Look::Bar {
            value: 20,
            max: 100
        }
    );
    let bars: Vec<&str> = integration
        .reads
        .iter()
        .flat_map(|read| read.lines.iter())
        .filter_map(|line| line.bar.as_ref())
        .map(|bar| bar.value.as_str())
        .collect();
    assert!(!bars.is_empty());
    assert!(
        bars.iter()
            .all(|value| value.contains("|round}") || value.contains("|count}"))
    );
    // The engine itself takes whole numbers only: the same bar without
    // `round` isn't drawn from 19.5.
    let file = r#"{"format": 1, "key": "pct", "name": "Pct", "version": "1.0.0", "needs_key": false,
        "reads": [{"path": "/q", "lines": [{"main": ["n"], "look": "bar",
                    "bar": {"value": "{cpu}", "max": "100"}}]}],
        "words": {"n": "Processor"}}"#;
    let plain = bottleship::integrations::read(file.as_bytes()).unwrap();
    let answer = serde_json::json!({"cpu": 19.5});
    let drawn = lines_from(&plain, &plain.reads[0], &answer, RECORDED_AT);
    assert!(drawn.map_or(true, |lines| lines.is_empty()));
}

/// A pretend Glances of one API version, answering with recorded answers
/// (5.0.0's and 4's, from real servers); `password` closes it like 5 does.
async fn pretend_glances(
    version: char,
    password: bool,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    let prefix = if version == '5' {
        "glances5"
    } else {
        "glances"
    };
    let api = format!("/api/{version}/");
    let answers = ["quicklook", "load", "fs"].map(|name| {
        (
            format!("{api}{name}"),
            recorded(&format!("{prefix}-{name}.json")).to_string(),
        )
    });
    pretend_app(move |request| {
        if password && header(request, "authorization").is_none() {
            return ("401 Unauthorized".into(), String::new());
        }
        match answers.iter().find(|(path, _)| *path == request.1) {
            Some((_, body)) => ("200 OK".into(), body.clone()),
            None => ("404 Not Found".into(), r#"{"detail":"Not Found"}"#.into()),
        }
    })
    .await
}

#[tokio::test]
async fn glances_4_and_5_both_fill_the_tile() {
    let integration = built_in("glances").unwrap();
    for (version, asked) in [
        ('4', vec!["/api/4/quicklook", "/api/4/load", "/api/4/fs"]),
        (
            '5',
            vec![
                "/api/4/quicklook",
                "/api/5/quicklook",
                "/api/4/load",
                "/api/5/load",
                "/api/4/fs",
                "/api/5/fs",
            ],
        ),
    ] {
        let (address, seen) = pretend_glances(version, true).await;
        let lines = bottleship::integrations::run(
            &integration,
            &target(&address),
            Some("glances:test-pass-1"),
            RECORDED_AT,
        )
        .await
        .unwrap();
        let shown = texts(&lines);
        assert_eq!(shown[0].0, "Processor", "{version}");
        // The disk list: the answer itself in 4, under `data` in 5.
        let disk = if version == '5' {
            "/data"
        } else {
            "/etc/resolv.conf"
        };
        assert!(
            shown
                .iter()
                .any(|(main, sub)| main == disk && sub.ends_with(" free")),
            "{version}: {shown:?}"
        );
        let paths: Vec<String> = seen.lock().unwrap().iter().map(|s| s.1.clone()).collect();
        assert_eq!(paths, asked, "{version}");
    }
    // A password Glances wants and none given: asked for, not "not found".
    let (address, _) = pretend_glances('5', true).await;
    let refused =
        bottleship::integrations::run(&integration, &target(&address), None, RECORDED_AT).await;
    assert_eq!(refused.unwrap_err(), bottleship::widgets::Problem::NoKey);
}

#[test]
fn netdata_text_numbers_go_through_count_and_its_bars_through_round() {
    let info = recorded("netdata-info.json");
    // `cores_total` and `ram_total` are text in Netdata's answer.
    assert_eq!(
        shown_read("netdata", 0, &info),
        vec![pair("16", "Cores · 23.5 GB memory"), pair("1", "Warnings")]
    );
    let cpu = recorded("netdata-cpu.json");
    let integration = built_in("netdata").unwrap();
    for index in 1..=3 {
        let lines = lines_from(&integration, &integration.reads[index], &cpu, RECORDED_AT).unwrap();
        assert_eq!(
            lines[0].look,
            bottleship::widgets::Look::Bar { value: 5, max: 100 },
            "{index}"
        );
        assert_eq!(lines[0].sub, "5%");
    }
    // Alerts only when there are some.
    let calm = serde_json::json!({"cores_total": "4", "ram_total": "8589934592",
        "alarms": {"normal": 3, "warning": 0, "critical": 0}});
    assert_eq!(
        shown_read("netdata", 0, &calm),
        vec![pair("4", "Cores · 8.0 GB memory")]
    );
}

#[test]
fn a_new_apps_read_never_shows_its_key() {
    // A hostile answer that repeats the key doesn't put it on a tile; the
    // engine drops such lines everywhere (see the unit tests), and here
    // every new file's words are checked to name no key placeholder.
    for key in [
        "warpgate",
        "proxmox",
        "homeassistant",
        "forgejo",
        "matomo",
        "ollama",
        "octoprint",
        "worldmonitor",
        "glances",
        "netdata",
    ] {
        let integration = built_in(key).unwrap();
        assert!(
            integration
                .words
                .values()
                .all(|words| !words.contains("{key}")),
            "{key}"
        );
        // Warpgate's who-line became admins-only (#396).
        let version = if key == "warpgate" { "1.1.0" } else { "1.0.0" };
        assert_eq!(integration.version, version, "{key}");
    }
}

// ----- #59: Transmission moved, its posted reads with a grant of their own ----

#[tokio::test]
async fn transmission_is_kept_with_its_post_grant_and_needs_it() {
    use bottleship::integrations::registry::{Source, available};
    let folder = tempfile::tempdir().unwrap();
    let config = bottleship::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth =
        bottleship::auth::Auth::new(db.clone(), bottleship::auth::SecretKey::random().unwrap());
    db.call(|db| {
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Torrents', 'transmission', 'http://127.0.0.1:9091', 1)",
            [],
        )
    })
    .await
    .unwrap();
    assert_eq!(
        auth.keep_moved_integrations(2).await.unwrap(),
        vec!["transmission".to_string()]
    );
    let granted: Vec<String> = db
        .read(|db| {
            db.prepare(
                "SELECT capability FROM capability_grants
                  WHERE holder_kind = 'plugin' AND holder = 'transmission' ORDER BY capability",
            )?
            .query_map([], |row| row.get(0))?
            .collect()
        })
        .await
        .unwrap();
    assert_eq!(
        granted,
        vec!["ask_app".to_string(), "post_to_app".to_string()]
    );
    let found = db.read(available).await.unwrap();
    let kept = found
        .iter()
        .find(|item| item.integration.key == "transmission")
        .unwrap();
    assert_eq!(kept.source, Source::Plugin("transmission".into()));
    assert!(kept.on);
    // Without its post grant, it isn't used.
    db.call(|db| {
        db.execute(
            "DELETE FROM capability_grants WHERE holder = 'transmission' AND capability = 'post_to_app'",
            [],
        )
    })
    .await
    .unwrap();
    let found = db.read(available).await.unwrap();
    assert!(
        found
            .iter()
            .all(|item| item.integration.key != "transmission")
    );
}

// ----- EverShop (library): answers recorded from EverShop 2.4.0 on dev-box,
// 2026-11-23, with two test orders -----------------------------------------------

#[test]
fn evershop_shows_its_orders_sales_and_todays_orders() {
    let integration = integration("evershop");
    let lifetime = recorded("evershop-lifetimesales.json");
    let lines = lines_from(&integration, &integration.reads[0], &lifetime, RECORDED_AT).unwrap();
    assert_eq!(
        texts(&lines),
        vec![
            ("2".to_string(), "Orders in all".to_string()),
            (
                "$1,259.50".to_string(),
                "Sales in all · 50% completed".to_string()
            ),
        ]
    );
    // The last of the six days is today; its count comes as text ("1").
    let daily = recorded("evershop-salestatistic.json");
    let lines = lines_from(&integration, &integration.reads[1], &daily, RECORDED_AT).unwrap();
    assert_eq!(
        texts(&lines),
        vec![("1".to_string(), "Orders today".to_string())]
    );
    // A sign-in page or an error instead of the numbers can't be read.
    let refused: Value = serde_json::json!({"error": {"status": 401, "message": "Unauthorized"}});
    assert!(lines_from(&integration, &integration.reads[0], &refused, RECORDED_AT).is_err());
    // Read every 5 minutes: EverShop allows 8 sign-ins per 15 minutes.
    assert_eq!(integration.every, Some(300));
    assert!(integration.private);
}

#[tokio::test]
async fn evershop_signs_in_and_sends_its_token_as_bearer() {
    let (address, seen) = pretend_app(|request| match request.1.as_str() {
        "/api/user/tokens" => (
            "200 OK".into(),
            r#"{"data":{"accessToken":"eyJ.abc.def","refreshToken":"r"}}"#.into(),
        ),
        "/api/lifetimesales" if header(request, "authorization") == Some("Bearer eyJ.abc.def") => (
            "200 OK".into(),
            r#"{"orders":3,"total":"€12,00","completed_percentage":100,"cancelled_percentage":0}"#
                .into(),
        ),
        "/api/salestatistic?period=daily"
            if header(request, "authorization") == Some("Bearer eyJ.abc.def") =>
        {
            (
                "200 OK".into(),
                r#"[{"total":0,"count":"0","time":"a"},{"total":0,"count":"0","time":"b"},{"total":0,"count":"0","time":"c"},{"total":0,"count":"0","time":"d"},{"total":0,"count":"0","time":"e"},{"total":"12.0000","count":"3","time":"f"}]"#.into(),
            )
        }
        _ => (
            "401 Unauthorized".into(),
            r#"{"error":{"status":401}}"#.into(),
        ),
    })
    .await;
    let lines = bottleship::integrations::run(
        &integration("evershop"),
        &target(&address),
        Some("shop@example.com:pa\"ss"),
        RECORDED_AT,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&lines),
        vec![
            ("3".to_string(), "Orders in all".to_string()),
            (
                "€12,00".to_string(),
                "Sales in all · 100% completed".to_string()
            ),
            ("3".to_string(), "Orders today".to_string()),
        ]
    );
    let seen = seen.lock().unwrap().clone();
    // The password goes in as JSON text, escaped.
    assert_eq!(
        (seen[0].0.as_str(), seen[0].3.as_str()),
        (
            "POST",
            r#"{"email":"shop@example.com","password":"pa\"ss"}"#
        )
    );
}

#[tokio::test]
async fn a_login_token_that_is_not_plain_header_text_is_refused() {
    let (address, _) = pretend_app(|request| match request.1.as_str() {
        "/api/user/tokens" => (
            "200 OK".into(),
            r#"{"data":{"accessToken":"abc\r\nX-Extra: 1"}}"#.into(),
        ),
        _ => ("200 OK".into(), r#"{"orders":1,"total":"$1"}"#.into()),
    })
    .await;
    let answer = bottleship::integrations::run(
        &integration("evershop"),
        &target(&address),
        Some("a@example.com:b"),
        RECORDED_AT,
    )
    .await;
    assert_eq!(answer, Err(bottleship::widgets::Problem::Unreadable));
}

#[test]
fn a_login_header_value_holds_the_token_once_and_nothing_else() {
    let file = |value: &str| {
        format!(
            r#"{{"format": 1, "key": "shop", "name": "Shop", "version": "1.0.0", "needs_key": true,
               "sign_in": {{"style": "login", "path": "/login", "body": "{{\"p\":\"{{key}}\"}}",
                           "token": "t", "header": "Authorization", "value": {value}}},
               "reads": [{{"path": "/q", "lines": [{{"main": ["n"]}}]}}],
               "words": {{"n": "{{n}}"}}}}"#
        )
    };
    assert!(bottleship::integrations::read(file(r#""Bearer {token}""#).as_bytes()).is_ok());
    assert!(bottleship::integrations::read(file(r#""Token token={token}""#).as_bytes()).is_ok());
    for bad in [
        r#""Bearer""#,
        r#""{token} {token}""#,
        r#""Bearer {token} {key}""#,
        r#""Bearer {token}\r\nX: y""#,
    ] {
        assert!(
            bottleship::integrations::read(file(bad).as_bytes()).is_err(),
            "{bad}"
        );
    }
}

// ----- #202: Nextcloud Calendar (built in): a two-week export recorded from
// Nextcloud 34 on dev-box, 2026-11-23, with Nextcloud expanding repeats ---------

/// 2026-11-23 00:00 UTC, the start of the recorded two weeks.
const RECORDED_202: i64 = 1_795_392_000;

#[test]
fn nextcloud_calendar_shows_the_next_two_weeks_with_repeats_expanded() {
    use bottleship::integrations::{Reader, readers};
    use bottleship::widgets::Look;
    let integration = built_in("nextcloud-calendar").unwrap();
    let read = &integration.reads[0];
    // Nextcloud expands repeating events itself, for a window in seconds.
    assert!(read.path.contains("expand=1"));
    assert!(read.path.contains("start={seconds:-3600}"));
    assert!(integration.private);
    let rows = readers::read(
        Reader::Calendar,
        &recorded_text("nextcloud-calendar-expanded.ics"),
    )
    .unwrap();
    let lines = lines_from(&integration, read, &rows, RECORDED_202).unwrap();
    // "Board games night" repeats every Monday at 19:00 in Los Angeles; the
    // week of 2026-11-30 was skipped (EXDATE), so it shows once here.
    assert_eq!(
        texts(&lines),
        vec![
            ("Board games night".to_string(), "Library".to_string()),
            ("Thanksgiving dinner".to_string(), String::new()),
            ("Example event - open me!".to_string(), String::new()),
            ("Market day".to_string(), String::new()),
        ]
    );
    // Monday 19:00 in Los Angeles is Tuesday 03:00 UTC.
    assert_eq!(lines[0].at, Some(1_795_489_200));
    assert!(lines.iter().all(|line| line.look == Look::Day));
}

/// Widget faces, part 4: pictures are fetched in the read run itself, with
/// the read's sign-in, asking for pictures; only real pictures are kept; a
/// redirect or an SVG never is; a run that wasn't asked to fetches none.
#[tokio::test]
async fn jellyfin_posters_are_fetched_while_reading_and_only_pictures_are_kept() {
    use bottleship::boards::line_pictures;
    use bottleship::integrations::run_view;
    // A lossless WebP's header, 96 by 125, written in plain ASCII.
    let webp = "RIFF\x11\0\0\0WEBPVP8L\x05\0\0\0/_\0\x1f\0".to_string();
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_string();
    let (address, seen) = pretend_app(move |(_, path, _, _)| {
        if path.starts_with("/Sessions") {
            let session = |id: &str| {
                serde_json::json!({"UserName": "robin", "DeviceName": "TV",
                    "NowPlayingItem": {"Id": id, "Name": format!("Film {id}")}})
            };
            let body = serde_json::json!([session("abc"), session("svg1"), session("moved")]);
            (
                "200 OK\r\nContent-Type: application/json".into(),
                body.to_string(),
            )
        } else if path.starts_with("/Items/abc/") {
            ("200 OK\r\nContent-Type: image/webp".into(), webp.clone())
        } else if path.starts_with("/Items/svg1/") {
            ("200 OK\r\nContent-Type: image/webp".into(), svg.clone())
        } else {
            (
                "302 Found\r\nLocation: http://169.254.169.254/".into(),
                String::new(),
            )
        }
    })
    .await;
    let jellyfin = built_in("jellyfin").unwrap();
    let now = bottleship::web::now();
    let poster = |id: &str| format!("/Items/{id}/Images/Primary?fillHeight=144&quality=80");

    // Not asked to: nothing fetched.
    let lines = run_view(
        &jellyfin,
        "",
        &target(&address),
        Some("k3y-k3y-k3y"),
        now,
        None,
    )
    .await
    .unwrap();
    assert_eq!(lines[0].picture.as_deref(), Some(poster("abc").as_str()));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|seen| !seen.1.starts_with("/Items"))
    );

    run_view(
        &jellyfin,
        "",
        &target(&address),
        Some("k3y-k3y-k3y"),
        now,
        Some((41, address.as_str())),
    )
    .await
    .unwrap();
    let kept = line_pictures::kept(41, &address, &poster("abc"), now);
    assert_eq!(kept.map(|(kind, _)| kind), Some("image/webp"));
    for never in ["svg1", "moved"] {
        assert!(
            line_pictures::kept(41, &address, &poster(never), now).is_none(),
            "{never}"
        );
    }
    // Asked as the read was: the key in its header, and for a picture.
    let asked: Vec<Seen> = seen.lock().unwrap().clone();
    let picture = asked.iter().find(|seen| seen.1 == poster("abc")).unwrap();
    assert!(
        header(picture, "authorization")
            .unwrap()
            .contains("k3y-k3y-k3y")
    );
    assert!(header(picture, "accept").unwrap().starts_with("image/"));
    // Nothing went to the address the redirect named.
    assert_eq!(
        asked
            .iter()
            .filter(|seen| seen.1.starts_with("/Items/moved"))
            .count(),
        1
    );
    // Kept now: the next read doesn't ask again.
    run_view(
        &jellyfin,
        "",
        &target(&address),
        Some("k3y-k3y-k3y"),
        now,
        Some((41, address.as_str())),
    )
    .await
    .unwrap();
    let again = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|seen| seen.1 == poster("abc"))
        .count();
    assert_eq!(again, 1);
}

/// GeoMetrikks (2026-11-30), from answers recorded off a real
/// GeoMetrikks 0.27.0 on dev-box reading a test Caddy log: numbers, then
/// countries with their counts; never addresses; unknown never shown as 0;
/// a key that can write refused.
#[test]
fn geometrikks_shows_numbers_and_countries_and_takes_only_a_read_key() {
    let integration = built_in("geometrikks").unwrap();
    assert!(integration.private, "it is about who visits");
    let day = &integration.views["visitors_24h"];
    let summary = recorded("geometrikks-summary.json");
    let numbers = lines_from(&integration, &day[0], &summary, RECORDED_AT).unwrap();
    let shown: Vec<(&str, &str)> = numbers
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        [("80", "Requests"), ("10", "Visitors"), ("5", "Countries")],
        "no server errors, still reading, no machine quiet"
    );
    let countries = recorded("geometrikks-top-countries.json");
    let rows = lines_from(&integration, &day[1], &countries, RECORDED_AT).unwrap();
    assert_eq!(rows[0].main, "United States");
    let cell = |line: &bottleship::widgets::Line, label: &str| {
        line.cells
            .iter()
            .find(|cell| cell.label == label)
            .map(|cell| cell.text.clone())
            .unwrap_or_default()
    };
    assert_eq!(
        (
            cell(&rows[0], "Requests"),
            cell(&rows[0], "Errors"),
            cell(&rows[0], "Visitors")
        ),
        ("40".into(), "4".into(), "5".into())
    );
    // Stopped reading, a machine quiet, server errors; traffic unknown says
    // why and shows no numbers at all.
    let mut trouble = summary.clone();
    trouble["ingestion"]["data"]["status"] = "degraded".into();
    trouble["instances"]["data"]["critical"] = 1.into();
    trouble["traffic"]["data"]["totals"]["status5xx"] = 3.into();
    let lines = lines_from(&integration, &day[0], &trouble, RECORDED_AT).unwrap();
    let mains: Vec<&str> = lines.iter().map(|line| line.main.as_str()).collect();
    assert!(mains.contains(&"3"), "{mains:?}");
    assert!(mains.contains(&"GeoMetrikks has stopped reading logs"));
    assert!(mains.contains(&"1 of 1 GeoMetrikks machines not checking in"));
    let unknown = serde_json::json!({
        "traffic": {"available": false, "reason": "database_unavailable", "data": null},
        "instances": {"available": false, "reason": "database_unavailable", "data": null},
        "ingestion": {"available": false, "reason": "x", "data": null},
        "crowdsec": {"available": false, "reason": "disabled", "data": null}
    });
    let lines = lines_from(&integration, &day[0], &unknown, RECORDED_AT).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(
        (lines[0].main.as_str(), lines[0].sub.as_str()),
        ("No traffic numbers", "database_unavailable")
    );
    // The connection check: a Read key passes, a key that can write doesn't.
    let connection = recorded("geometrikks-connection.json");
    let ok = lines_from(
        &integration,
        &integration.reads[0],
        &connection,
        RECORDED_AT,
    )
    .unwrap();
    assert_eq!(ok[0].main, "Read-only key");
    assert!(integration.key_check.is_some());
    // The file never asks GeoMetrikks for addresses, cities or paths.
    for read in integration.all_reads() {
        for asked in [
            "top-ips",
            "top-cities",
            "top-urls",
            "access-logs",
            "geo-locations",
        ] {
            assert!(!read.path.contains(asked), "{}", read.path);
        }
    }
}

/// Against a real GeoMetrikks, only when asked (`GEOMETRIKKS_URL` and
/// `GEOMETRIKKS_KEY_FILE` set; `cargo test -- --ignored live_geometrikks`).
#[tokio::test]
#[ignore = "needs a running GeoMetrikks"]
async fn live_geometrikks() {
    let (Ok(address), Ok(key_file)) = (
        std::env::var("GEOMETRIKKS_URL"),
        std::env::var("GEOMETRIKKS_KEY_FILE"),
    ) else {
        return;
    };
    let key = std::fs::read_to_string(key_file).unwrap();
    let integration = built_in("geometrikks").unwrap();
    let own = bottleship::integrations::run(&integration, &target(&address), Some(key.trim()), 0)
        .await
        .unwrap();
    assert_eq!(own[0].main, "Read-only key");
    for view in ["visitors_24h", "visitors_7d", "visitors_30d"] {
        let lines = bottleship::integrations::run_view(
            &integration,
            view,
            &target(&address),
            Some(key.trim()),
            0,
            None,
        )
        .await
        .unwrap();
        println!(
            "{view}: {:?}",
            lines.iter().map(|l| (&l.main, &l.sub)).collect::<Vec<_>>()
        );
        assert!(lines.iter().any(|line| line.sub == "Requests"), "{view}");
        assert!(lines.iter().any(|line| !line.cells.is_empty()), "{view}");
    }
}

/// A GeoMetrikks key that can write is never used: the key check runs before
/// every read, the Visitor map's views included, and says so in its words.
#[tokio::test]
async fn a_geometrikks_key_that_can_write_is_refused_before_any_read() {
    use bottleship::integrations::run_view;
    use bottleship::widgets::Problem;
    for (scope, works) in [("read", true), ("read_write", false)] {
        let summary = recorded("geometrikks-summary.json").to_string();
        let countries = recorded("geometrikks-top-countries.json").to_string();
        let (address, seen) = pretend_app(move |(_, path, _, _)| {
            let body = if path.starts_with("/api/v1/auth/connection") {
                format!(r#"{{"mode":"apiKey","appVersion":"0.27.0","scope":"{scope}"}}"#)
            } else if path.starts_with("/api/v1/integration/summary") {
                summary.clone()
            } else {
                countries.clone()
            };
            ("200 OK\r\nContent-Type: application/json".into(), body)
        })
        .await;
        let found = run_view(
            &built_in("geometrikks").unwrap(),
            "visitors_7d",
            &target(&address),
            Some("gmk_test"),
            0,
            None,
        )
        .await;
        let asked: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|seen| seen.1.clone())
            .collect();
        assert!(asked[0].starts_with("/api/v1/auth/connection"), "{asked:?}");
        if works {
            assert!(found.unwrap().iter().any(|line| line.sub == "Requests"));
        } else {
            assert_eq!(found.unwrap_err(), Problem::KeyTooStrong);
            assert_eq!(asked.len(), 1, "nothing else asked with a write key");
        }
    }
}

/// #396: who is watching or connected, and on what, is for admins only.
/// Everyone else's copy of each line has neither, in the small words or
/// the table's cells, for Jellyfin, Plex and Warpgate.
#[test]
fn who_is_watching_is_only_for_admins() {
    let jellyfin: Value = serde_json::from_str(
        r#"[{"UserName":"robin","DeviceName":"Living room TV",
             "PlayState":{"PositionTicks":150000000,"IsPaused":true},
             "NowPlayingItem":{"Id":"abc","Name":"Test Pattern (2026)","Type":"Movie","RunTimeTicks":600230000}}]"#,
    )
    .unwrap();
    let plex: Value = serde_json::from_str(
        r#"{"MediaContainer":{"size":1,"Metadata":[
            {"title":"Test Pattern (2026)","viewOffset":0,"duration":600000,
             "User":{"title":"robin"},"Player":{"title":"Living room TV","state":"paused"}}]}}"#,
    )
    .unwrap();
    let warpgate = recorded("warpgate-sessions.json");
    let cases = [
        ("jellyfin", &jellyfin, vec!["robin", "Living room TV"]),
        ("plex", &plex, vec!["robin", "Living room TV"]),
        ("warpgate", &warpgate, vec!["alice", "nas-ssh"]),
    ];
    for (key, answer, names) in cases {
        let integration = built_in(key).unwrap();
        let read = integration
            .reads
            .iter()
            .find(|read| read.lines.iter().any(|line| !line.admins_only.is_empty()))
            .unwrap();
        let lines = lines_from(&integration, read, answer, RECORDED_AT).unwrap();
        assert!(!lines.is_empty(), "{key}");
        let all = |lines: &[bottleship::widgets::Line]| {
            lines
                .iter()
                .map(|line| {
                    let cells: Vec<&str> = line
                        .cells
                        .iter()
                        .flat_map(|cell| [cell.label.as_str(), cell.text.as_str()])
                        .collect();
                    format!("{} | {} | {}", line.main, line.sub, cells.join(" "))
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        // Admins see the names, as before.
        let admins = all(&lines);
        for name in &names {
            assert!(admins.contains(name), "{key}: {name} in {admins}");
        }
        // Everyone else doesn't, also after the lines are stored and read
        // back (the board shows stored lines).
        let stored =
            bottleship::widgets::from_stored(&bottleship::widgets::to_stored_up_to(&lines, 50));
        for lines in [lines.clone(), stored] {
            let shared: Vec<_> = lines
                .into_iter()
                .map(bottleship::widgets::Line::for_everyone)
                .collect();
            let everyone = all(&shared);
            for name in &names {
                assert!(!everyone.contains(name), "{key}: {name} in {everyone}");
            }
            assert!(shared.iter().all(|line| !line.main.is_empty()), "{key}");
        }
    }
}

/// Step 64 (Homarr parity). The answers in tests/data are written by hand
/// from each app's documented shape (not recorded from a running app).
#[test]
fn the_homarr_extras_read_their_apps_answers() {
    assert_eq!(
        shown_read("speedtest-tracker", 0, &recorded("speedtest-latest.json")),
        [
            pair("780.00 Mbps", "Download · ping 12 ms"),
            pair("96.00 Mbps", "Upload")
        ]
    );
    assert_eq!(
        shown_read("paperless-ngx", 0, &recorded("paperless-statistics.json")),
        [pair("1284", "Documents"), pair("7", "In the inbox")]
    );
    assert_eq!(
        shown_read("traefik", 0, &recorded("traefik-overview.json")),
        [
            pair("14", "Routers · 12 services"),
            pair("2", "Routers with errors"),
            pair("1", "Routers with warnings")
        ]
    );
    assert_eq!(
        shown_read("wud", 0, &recorded("wud-containers.json")),
        [pair("2", "Containers watched")]
    );
    for key in ["speedtest-tracker", "paperless-ngx", "traefik", "wud"] {
        assert!(bottleship::integrations::private_by_default(key), "{key}");
    }
}

#[test]
fn the_vpn_the_deploy_tool_and_the_usenet_client_read_their_answers() {
    // Hand-written from each app's documented shape, not recorded.
    assert_eq!(
        shown_read("gluetun", 0, &recorded("gluetun-status.json")),
        [pair("Connected", "VPN")]
    );
    assert_eq!(
        shown_read("gluetun", 1, &recorded("gluetun-ip.json")),
        [pair("203.0.113.9", "Munich, Germany")]
    );
    assert_eq!(
        shown_read("coolify", 0, &recorded("coolify-servers.json")),
        [pair("2", "Servers")]
    );
    assert_eq!(
        shown_read("coolify", 1, &recorded("coolify-applications.json")),
        [pair("1", "Applications")]
    );
    assert_eq!(
        shown_read("sabnzbd", 0, &recorded("sabnzbd-queue.json")),
        [
            pair("Downloading", "2.0 MB/s · 1.5 GB left"),
            pair("3", "In the queue")
        ]
    );
}

/// #589: Dockhand, read through its own metrics page, which needs no key (its
/// API tokens carry all of their user's rights in the free edition, so none is
/// kept). The answer is recorded from a real Dockhand 1.0.62 looking at a
/// small Podman with one stack and containers in every state, and a second
/// environment that does not answer; only the `dockhand_` lines are kept.
#[test]
fn dockhand_shows_containers_stacks_updates_and_environments_that_are_down() {
    let answer = metrics_answer(&recorded_text("dockhand-metrics.txt"));
    assert_eq!(
        shown("dockhand", &answer),
        [
            pair("2", "Containers running"),
            // Paused, exited, stopped and created.
            pair("4", "Containers not running"),
            pair("1", "Stacks"),
            pair("0", "Updates waiting"),
            pair("remote isn't answering", ""),
        ]
    );
    assert!(bottleship::integrations::private_by_default("dockhand"));
    let integration = built_in("dockhand").unwrap();
    assert!(!integration.needs_key);
    assert_eq!(
        integration
            .health
            .as_ref()
            .map(|health| health.path.as_str()),
        Some("/api/health")
    );
    // Updates add up over the environments; every one up says nothing more.
    let more = "dockhand_containers{env=\"a\",env_id=\"1\",state=\"running\"} 3\n\
dockhand_containers{env=\"b\",env_id=\"2\",state=\"running\"} 5\n\
dockhand_stacks_count{env=\"a\",env_id=\"1\"} 2\n\
dockhand_stacks_count{env=\"b\",env_id=\"2\"} 4\n\
dockhand_updates_available{env=\"a\",env_id=\"1\"} 2\n\
dockhand_updates_available{env=\"b\",env_id=\"2\"} 7\n\
dockhand_env_up{env=\"a\",env_id=\"1\"} 1\n\
dockhand_env_up{env=\"b\",env_id=\"2\"} 1\n";
    let shown_more = shown("dockhand", &metrics_answer(more));
    assert_eq!(shown_more[0], pair("8", "Containers running"));
    assert!(shown_more.contains(&pair("6", "Stacks")), "{shown_more:?}");
    assert!(
        shown_more.contains(&pair("9", "Updates waiting")),
        "{shown_more:?}"
    );
    assert!(
        shown_more
            .iter()
            .all(|(main, _)| !main.contains("answering")),
        "{shown_more:?}"
    );
    // A sign-in page is not metrics: nothing is read from it.
    assert!(
        bottleship::integrations::readers::read(
            bottleship::integrations::Reader::Metrics,
            "<!doctype html><html>Sign in</html>"
        )
        .is_none()
    );
}

/// #589: Youtarr, read with its read-only status key (role `status_read`),
/// which reaches only `GET /api/status/summary`: tried against the real app,
/// the key was refused (403) on its settings, channel list and download route.
/// The answer is from a real Youtarr 1.97.2 whose database was filled by hand
/// (YouTube refused this machine, so nothing could be downloaded for real):
/// three followed channels, four videos on disk, a finished run with a
/// failure, and downloads paused by Youtarr's own storage limit.
#[test]
fn youtarr_shows_its_library_the_last_run_and_the_newest_downloads() {
    let answer = recorded("youtarr-status-summary.json");
    assert_eq!(
        shown_read("youtarr", 0, &answer),
        [
            pair("3", "Channels followed"),
            pair("4", "Videos on disk"),
            pair("4.0 GB", "Used by downloads"),
            pair("Downloads paused", "A storage limit is reached"),
            pair("Last run: 3 downloaded", "1 failed"),
        ]
    );
    assert_eq!(
        shown_read("youtarr", 1, &answer),
        [
            pair("Fifth test video", "Test channel three"),
            pair("Third test video", "Test channel two"),
            pair("Second test video", "Test channel one"),
        ]
    );
    let integration = built_in("youtarr").unwrap();
    assert!(integration.needs_key);
    assert!(bottleship::integrations::private_by_default("youtarr"));
    // Nothing paused, a run with no failures, one download going.
    let mut busy = answer.clone();
    busy["downloads"]["paused"] = Value::Bool(false);
    busy["downloads"]["videosDownloading"] = Value::from(2);
    busy["lastRun"]["failed"] = Value::from(0);
    assert_eq!(
        shown_read("youtarr", 0, &busy)[3..],
        [
            pair("2", "Downloading now"),
            pair("Last run: 3 downloaded", "")
        ]
    );
    // No run yet, nothing downloaded: those lines are simply left out.
    let mut fresh = answer;
    fresh["lastRun"] = Value::Null;
    fresh["recentDownloads"] = Value::Array(Vec::new());
    assert!(
        shown_read("youtarr", 0, &fresh)
            .iter()
            .all(|(main, _)| !main.starts_with("Last run"))
    );
    assert!(shown_read("youtarr", 1, &fresh).is_empty());
}

/// The Speedtest Tracker tile on a real answer. Speedtest Tracker 1.15.3 names
/// its readable speeds `download_bits_human`; older versions said
/// `download_bits_humanized`, and the tile read only that one, so on 1.15.3 it
/// showed "Unreadable". `speedtest-latest-1-15.json` is the real
/// `/api/v1/results/latest` answer of a throwaway 1.15.3 holding results
/// written into its database by hand (no speed test could run there).
#[test]
fn speedtest_tracker_reads_the_current_and_the_older_field_names() {
    assert_eq!(
        shown_read(
            "speedtest-tracker",
            0,
            &recorded("speedtest-latest-1-15.json")
        ),
        [
            pair("836.00 Mbps", "Download · ping 11 ms"),
            pair("95.04 Mbps", "Upload")
        ]
    );
    // The older name still works (the hand-written answer of an older version).
    assert_eq!(
        shown_read("speedtest-tracker", 0, &recorded("speedtest-latest.json")),
        [
            pair("780.00 Mbps", "Download · ping 12 ms"),
            pair("96.00 Mbps", "Upload")
        ]
    );
}

/// Its history (#588), from a throwaway 1.15.3 holding results written by
/// hand: a heading with the three lines, and the graph from the results.
#[test]
fn speedtest_tracker_shows_its_history() {
    let tracker = built_in("speedtest-tracker").unwrap();
    let week = lines_from(
        &tracker,
        &tracker.reads[2],
        &recorded("speedtest-stats.json"),
        RECORDED_AT,
    )
    .unwrap();
    assert_eq!(week.len(), 3);
    assert!(
        week.iter()
            .all(|line| line.heading.as_deref() == Some("Last 7 days · 46 results"))
    );
    assert_eq!(week[0].main, "702.89 Mbps");
    assert_eq!(
        week[0].sub,
        "Download · best 836.00 Mbps · worst 444.60 Mbps"
    );
    assert_eq!(week[2].main, "16 ms");
    let graph = lines_from(
        &tracker,
        &tracker.reads[3],
        &recorded("speedtest-results.json"),
        RECORDED_AT,
    )
    .unwrap();
    // Oldest first, in megabits.
    assert_eq!(graph[0].graph, [445, 798, 836]);
}

/// #589: ReCasaOS, read with its Read only token. The answer is recorded from
/// ReCasaOS 0.5.339 in a virtual machine, as it was given; the network rate is
/// in bytes a second, and is null until the second reading after a start.
#[test]
fn recasaos_shows_processor_memory_network_and_volumes() {
    let answer: serde_json::Value =
        serde_json::from_str(&recorded_text("recasaos-summary.json")).unwrap();
    let lines = shown("recasaos", &answer);
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(
        lines.iter().any(|(main, _)| main == "Processor"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|(main, _)| main == "1.3 KB/s"),
        "{lines:?}"
    );
    assert!(lines.iter().any(|(main, _)| main == "System"), "{lines:?}");
    assert!(bottleship::integrations::private_by_default("recasaos"));
    assert!(built_in("recasaos").unwrap().needs_key);
}

#[test]
fn frigate_shows_its_cameras_and_what_they_saw() {
    let read =
        |name: &str| -> serde_json::Value { serde_json::from_str(&recorded_text(name)).unwrap() };
    let integration = built_in("frigate").unwrap();
    let lines = lines_from(
        &integration,
        &integration.reads[0],
        &read("frigate-stats.json"),
        RECORDED_AT,
    )
    .unwrap();
    let said: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(said, [("driveway", "online"), ("garden", "offline")]);
    let lines = lines_from(
        &integration,
        &integration.reads[1],
        &read("frigate-events.json"),
        RECORDED_AT,
    )
    .unwrap();
    assert_eq!(lines[0].main, "Cat");
    assert_eq!(lines[0].sub, "driveway \u{b7} left_side \u{b7} gate");
    assert_eq!(lines[0].at, Some(1_798_029_505));
    assert_eq!(
        lines[0].picture.as_deref(),
        Some("/api/events/1798029505.495821-mbb5yg/thumbnail.jpg")
    );
    assert!(bottleship::integrations::private_by_default("frigate"));
}

/// Frigate's sign-in as the real one answers: the cookie, and nothing else.
async fn pretend_frigate() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(|request| {
        if request.1 == "/api/login" {
            return if request.3.contains("a made-up pass:word 1") {
                (
                    "200 OK\r\nSet-Cookie: frigate_token=a.long.token; HttpOnly; Path=/".into(),
                    String::new(),
                )
            } else {
                (
                    "401 Unauthorized".into(),
                    r#"{"message":"Login failed"}"#.into(),
                )
            };
        }
        if header(request, "cookie") != Some("frigate_token=a.long.token") {
            return ("401 Unauthorized".into(), String::new());
        }
        match request.1.split('?').next().unwrap_or("") {
            "/api/stats" => ("200 OK".into(), recorded_text("frigate-stats.json")),
            "/api/events" => ("200 OK".into(), recorded_text("frigate-events.json")),
            _ => ("404 Not Found".into(), String::new()),
        }
    })
    .await
}

#[tokio::test]
async fn frigate_signs_in_with_a_cookie_and_an_empty_answer() {
    use bottleship::widgets::Problem;
    let integration = built_in("frigate").unwrap();
    let (address, _) = pretend_frigate().await;
    let key = Some("looker:a made-up pass:word 1");
    let lines = bottleship::integrations::run(&integration, &target(&address), key, RECORDED_AT)
        .await
        .unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    let wrong = Some("looker:something else");
    let refused =
        bottleship::integrations::run(&integration, &target(&address), wrong, RECORDED_AT).await;
    assert_eq!(refused, Err(Problem::Refused));
}

// Mastodon (#525) ---------------------------------------------------------------

/// A made-up Mastodon: the server's page is open, the admin pages answer
/// only a token that may read them.
fn pretend_mastodon_answers(admin: bool) -> impl Fn(&Seen) -> (String, String) + Send + Sync {
    move |request| {
        let token = header(request, "authorization").unwrap_or("");
        if token != "Bearer good" {
            return (
                "401 Unauthorized".into(),
                r#"{"error":"The access token is invalid"}"#.into(),
            );
        }
        match request.1.split('?').next().unwrap_or("") {
            "/api/v2/instance" => (
                "200 OK".into(),
                r#"{"version":"4.4.3","usage":{"users":{"active_month":1234}}}"#.into(),
            ),
            "/api/v1/admin/reports" if admin => {
                ("200 OK".into(), r#"[{"id":"1"},{"id":"2"}]"#.into())
            }
            "/api/v2/admin/accounts" if admin => ("200 OK".into(), r#"[{"id":"9"}]"#.into()),
            _ => (
                "403 Forbidden".into(),
                r#"{"error":"This action is not allowed"}"#.into(),
            ),
        }
    }
}

#[tokio::test]
async fn mastodon_shows_its_version_and_what_waits_for_an_admin() {
    let integration = built_in("mastodon-admin").unwrap();
    let (address, seen) = pretend_app(pretend_mastodon_answers(true)).await;
    let lines = bottleship::integrations::run(&integration, &target(&address), Some("good"), 0)
        .await
        .unwrap();
    let shown: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| (line.main.as_str(), line.sub.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("4.4.3", "Mastodon \u{b7} 1,234 active this month"),
            ("2", "Reports waiting"),
            ("1", "Sign-ups waiting"),
        ]
    );
    // Only reading: never anything but GET.
    assert!(seen.lock().unwrap().iter().all(|got| got.0 == "GET"));
    // Only the v2 list takes `status`; v1 ignores it and sends every account.
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|got| got.1 == "/api/v2/admin/accounts?status=pending&limit=200")
    );
}

#[tokio::test]
async fn mastodon_without_admin_rights_shows_the_server_and_the_admin_choice_is_refused() {
    use bottleship::widgets::Problem;
    let (address, _) = pretend_app(pretend_mastodon_answers(false)).await;
    let plain = built_in("mastodon").unwrap();
    let lines = bottleship::integrations::run(&plain, &target(&address), Some("good"), 0)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].main, "4.4.3");
    // The admin choice with a token that can't read reports says so.
    let admin = built_in("mastodon-admin").unwrap();
    let refused = bottleship::integrations::run(&admin, &target(&address), Some("good"), 0).await;
    assert_eq!(refused, Err(Problem::Refused));
}

#[tokio::test]
async fn mastodon_says_a_wrong_token_and_a_server_that_is_off() {
    use bottleship::widgets::Problem;
    let integration = built_in("mastodon").unwrap();
    let (address, _) = pretend_app(pretend_mastodon_answers(true)).await;
    let wrong =
        bottleship::integrations::run(&integration, &target(&address), Some("bad"), 0).await;
    assert_eq!(wrong, Err(Problem::Refused));
    let gone = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
    };
    let off = bottleship::integrations::run(&integration, &target(&gone), Some("good"), 0).await;
    assert!(off.is_err());
    assert_ne!(off, Err(Problem::Refused));
}

#[test]
fn the_ups_firewalls_transcoder_and_other_new_apps_read_their_answers() {
    // Hand-written from each app's documented shape, not recorded.
    let ups = metrics_answer(
        "# TYPE ups_battery_charge gauge\nups_battery_charge{ups=\"rack\",server=\"nut:3493\"} 97\n\
         ups_ups_load{ups=\"rack\",server=\"nut:3493\"} 23\nups_battery_runtime{ups=\"rack\",server=\"nut:3493\"} 4200\n",
    );
    assert_eq!(shown_read("peanut", 0, &ups), [pair("97%", "Battery rack")]);
    assert_eq!(shown_read("peanut", 1, &ups), [pair("23%", "Load rack")]);
    assert_eq!(
        shown_read("peanut", 2, &ups),
        [pair("1 h 10 min", "Runtime rack")]
    );
    assert_eq!(
        shown_read(
            "llamacpp",
            0,
            &serde_json::json!({"data": [{"id": "qwen-7b.gguf"}]})
        ),
        [pair("qwen-7b.gguf", "Model loaded")]
    );
    let slots =
        serde_json::json!([{"id": 0, "is_processing": true}, {"id": 1, "is_processing": false}]);
    assert_eq!(shown_read("llamacpp", 1, &slots), [pair("2", "Slots")]);
    assert_eq!(
        shown_read("llamacpp", 2, &slots),
        [pair("1", "Slots working")]
    );
    assert_eq!(
        shown_read(
            "opnsense",
            0,
            &serde_json::json!({"name": "fw.example.lan", "versions": ["OPNsense 25.1"]})
        ),
        [pair("OPNsense 25.1", "fw.example.lan")]
    );
    assert_eq!(
        shown_read(
            "pfsense",
            1,
            &serde_json::json!({"data": {"cpu_usage": 12.4, "mem_usage": 41}})
        ),
        [pair("12%", "Processor"), pair("41%", "Memory")]
    );
    assert_eq!(
        shown_read(
            "tdarr",
            0,
            &serde_json::json!({"pieStats": {"totalFiles": 1520, "totalTranscodeCount": 310,
                "totalHealthCheckCount": 0, "sizeDiff": 84.26}})
        ),
        [
            pair("1,520", "Files in libraries"),
            pair("310", "Transcoded"),
            pair("84.3 GB", "Space saved")
        ]
    );
    assert_eq!(
        shown_read(
            "patchmon",
            0,
            &serde_json::json!({"total_hosts": 9, "hosts_needing_updates": 3, "security_updates": 0,
                "total_outdated_packages": 41})
        ),
        [
            pair("3", "Hosts needing updates · of 9"),
            pair("41", "Outdated packages")
        ]
    );
    assert_eq!(
        shown_read(
            "thingport",
            0,
            &serde_json::json!({"model_count": 4200, "collection_count": 12,
                "category_count": 30, "author_count": 77})
        ),
        [
            pair("4,200", "Models"),
            pair("12", "Collections"),
            pair("30", "Categories"),
            pair("77", "Authors")
        ]
    );
    assert_eq!(
        shown_read(
            "umami",
            1,
            &serde_json::json!({"data": [{"name": "Blog", "domain": "blog.example.com"}, {"name": "Shop"}]})
        ),
        [pair("2", "Websites")]
    );
    for key in [
        "peanut",
        "llamacpp",
        "opnsense",
        "pfsense",
        "tdarr",
        "patchmon",
        "thingport",
        "umami",
    ] {
        assert!(bottleship::integrations::private_by_default(key), "{key}");
    }
}

#[test]
fn a_key_that_goes_into_the_address_is_plain_and_only_built_in_files_may_use_it() {
    use bottleship::integrations::path_key_ok;
    for fine in [
        "AAPL",
        "BRK-B",
        "play.example.org",
        "play.example.org:25565",
        "homarr-labs/homarr",
    ] {
        assert!(path_key_ok(fine), "{fine}");
    }
    for bad in [
        "",
        "/etc",
        "a/",
        "a//b",
        "a/../b",
        "a b",
        "a?b=c",
        "a#b",
        "%2e%2e",
        "host\r\nx",
        "a@b",
    ] {
        assert!(!path_key_ok(bad), "{bad:?}");
    }
    for key in ["stock", "minecraft", "releases", "timetable"] {
        let file = built_in(key).unwrap();
        assert!(file.key_is_path(), "{key}");
        assert!(
            file.reads
                .iter()
                .all(|read| read.path.matches("{key}").count() == 1)
        );
    }
    // A plugin's file with the sign-in is refused.
    let text = std::fs::read_to_string("integrations/stock.json").unwrap();
    assert!(bottleship::integrations::read(text.as_bytes()).is_err());
}

#[tokio::test]
async fn the_stock_game_server_and_release_services_ask_for_their_key_in_the_address() {
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    // A pretend quote service.
    let (address, seen) = pretend_app(|(_, path, _, _)| {
        if path.starts_with("/v8/finance/chart/AAPL?") {
            (
                "200 OK".into(),
                r#"{"chart": {"result": [{"meta": {"symbol": "AAPL", "currency": "USD",
                    "regularMarketPrice": 259.37, "chartPreviousClose": 257.1}}]}}"#
                    .into(),
            )
        } else {
            ("404 Not Found".into(), "{}".into())
        }
    })
    .await;
    let found = run_all(
        &built_in("stock").unwrap(),
        &target(&address),
        Some("AAPL"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(found.lines[0].main, "$259.37");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|(_, path, _, _)| path.starts_with("/v8/finance/chart/AAPL?"))
    );
    // A key that could name another path is never sent.
    for bad in ["../x", "a//b", "/etc/passwd", "AAPL?x=1"] {
        let refused = run_all(
            &built_in("stock").unwrap(),
            &target(&address),
            Some(bad),
            RECORDED_AT,
            None,
        )
        .await;
        assert_eq!(refused.map(|_| ()), Err(Problem::NoKey), "{bad}");
    }
    // The game server and the release services, from their documented answers.
    let server = serde_json::json!({"online": true, "hostname": "play.example.org",
        "players": {"online": 3, "max": 20}, "version": "1.21.4"});
    let mains: Vec<String> = shown_read("minecraft", 0, &server)
        .into_iter()
        .map(|(main, _)| main)
        .collect();
    assert_eq!(mains, ["Online", "3 of 20", "1.21.4"]);
    let off: Vec<String> = shown_read("minecraft", 0, &serde_json::json!({"online": false}))
        .into_iter()
        .map(|(main, _)| main)
        .collect();
    assert_eq!(off, ["Offline"]);
    let board = serde_json::json!({"stop": {"id": "8503000", "name": "Einsiedeln"},
        "connections": [{"time": "2026-12-13 13:46:00", "line": "S40",
            "terminal": {"id": "8503000", "name": "Zuerich HB"}}]});
    assert_eq!(shown_read("timetable", 0, &board)[0].0, "Zuerich HB");
    let release = serde_json::json!({"tag_name": "v1.2.3", "name": "Homarr 1.2.3",
        "published_at": "2026-12-01T10:00:00Z"});
    assert_eq!(shown_read("releases", 0, &release)[0].0, "v1.2.3");
}

#[tokio::test]
async fn wazuh_signs_in_with_basic_auth_and_no_body_then_sends_the_token() {
    use base64::Engine;
    use bottleship::integrations::run_all;
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("wazuh-wui:Secret1")
    );
    let expected = basic.clone();
    let (address, seen) = pretend_app(move |(method, path, headers, body)| {
        let header = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        match (method.as_str(), path.as_str()) {
            ("POST", "/security/user/authenticate")
                if header("authorization") == Some(expected.as_str()) && body.is_empty() =>
            {
                (
                    "200 OK".into(),
                    r#"{"data": {"token": "abc.def.ghi"}, "error": 0}"#.into(),
                )
            }
            ("GET", "/agents/summary/status")
                if header("authorization") == Some("Bearer abc.def.ghi") =>
            {
                (
                    "200 OK".into(),
                    r#"{"data": {"connection": {"active": 12, "disconnected": 1,
                    "never_connected": 0, "pending": 0, "total": 13}}, "error": 0}"#
                        .into(),
                )
            }
            ("DELETE", "/security/user/authenticate") => ("200 OK".into(), "{}".into()),
            _ => ("401 Unauthorized".into(), "{}".into()),
        }
    })
    .await;
    let found = run_all(
        &built_in("wazuh").unwrap(),
        &target(&address),
        Some("wazuh-wui:Secret1"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    let mains: Vec<&str> = found.lines.iter().map(|line| line.main.as_str()).collect();
    assert_eq!(mains, ["12", "1"]);
    let methods: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(method, path, _, _)| format!("{method} {path}"))
        .collect();
    assert_eq!(
        methods.first().map(String::as_str),
        Some("POST /security/user/authenticate")
    );
    assert_eq!(
        methods.last().map(String::as_str),
        Some("DELETE /security/user/authenticate")
    );
    // The password never lands on a line.
    assert!(
        found
            .lines
            .iter()
            .all(|line| !line.main.contains("Secret1") && !line.sub.contains("Secret1"))
    );
}

#[tokio::test]
#[allow(clippy::result_large_err)]
async fn archive_team_warrior_is_listened_to_for_a_moment_and_never_trusted() {
    use bottleship::integrations::run_all;
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen_path = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let kept = seen_path.clone();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_hdr_async(
            tcp,
            |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
             response: tokio_tungstenite::tungstenite::handshake::server::Response| {
                *kept.lock().unwrap() = request.uri().path().to_string();
                Ok(response)
            },
        )
        .await
        .unwrap();
        socket.send(Message::text("o")).await.unwrap();
        let frames = serde_json::to_string(&[
            r#"{"event_name":"warrior.status","message":{"status":"Running"}}"#,
            r#"{"event_name":"pipeline.start_item","message":{"item":{"id":"a","name":"x"}}}"#,
        ])
        .unwrap();
        socket
            .send(Message::text(format!("a{frames}")))
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let _ = socket.close(None).await;
    });
    let found = run_all(
        &built_in("archiveteam-warrior").unwrap(),
        &target(&address),
        None,
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(found.lines[0].main, "Running");
    assert_eq!(found.lines[1].main, "1");
    let path = seen_path.lock().unwrap().clone();
    assert!(
        path.starts_with('/') && path.ends_with("/websocket"),
        "{path}"
    );
    // A plugin's file may not use the reader.
    let text = std::fs::read_to_string("integrations/archiveteam-warrior.json").unwrap();
    assert!(bottleship::integrations::read(text.as_bytes()).is_err());
}

#[test]
fn opnsense_and_pfsense_arp_and_leases_become_checked_devices() {
    use bottleship::integrations::devices_from;
    // Hand-written from OPNsense's and pfSense's documented answers (their
    // own field names, made-up values), not recorded from a firewall.
    let opn = built_in("opnsense").unwrap();
    // The ARP table and the two kinds of leases, then three for the map:
    // the line to the internet, the firewall itself and its name.
    assert_eq!(opn.reads.len(), 8);
    assert!(
        opn.reads[2..]
            .iter()
            .all(|read| read.optional && read.lines.is_empty())
    );
    let found = devices_from(&opn.reads[2], &recorded("opnsense-arp.json")).unwrap();
    let macs: Vec<&str> = found.iter().map(|d| d.mac.as_str()).collect();
    assert_eq!(
        macs,
        [
            "02:00:00:aa:00:01",
            "02:00:00:aa:00:02",
            "02:00:00:aa:00:03"
        ]
    );
    assert_eq!(found[0].name.as_deref(), Some("nas"));
    assert_eq!(found[0].ips[0].to_string(), "192.168.1.20");
    assert_eq!(found[0].maker.as_deref(), Some("Made Up Devices Ltd"));
    // No name and no maker is nothing, not an empty word; markup stays text.
    assert_eq!(
        (found[1].name.as_deref(), found[1].maker.as_deref()),
        (None, None)
    );
    assert_eq!(found[2].name.as_deref(), Some("<script>x</script>"));
    // Access denied is an error, not an empty network.
    let denied = serde_json::json!({"status": 403, "message": "Forbidden"});
    assert!(devices_from(&opn.reads[2], &denied).is_err());

    let pf = built_in("pfsense").unwrap();
    // The ARP table and the leases, then three for the map: the firewall
    // itself, its line to the internet and its name.
    assert_eq!(pf.reads.len(), 7);
    assert!(
        pf.reads[2..]
            .iter()
            .all(|read| read.optional && read.lines.is_empty())
    );
    let arp = devices_from(&pf.reads[2], &recorded("pfsense-arp.json")).unwrap();
    // The row with no hardware address makes no device.
    let macs: Vec<&str> = arp.iter().map(|d| d.mac.as_str()).collect();
    assert_eq!(macs, ["02:00:00:bb:00:01", "02:00:00:bb:00:02"]);
    assert_eq!(arp[0].name.as_deref(), Some("printer"));
    assert_eq!(arp[1].name, None);
    let leases = devices_from(&pf.reads[3], &recorded("pfsense-leases.json")).unwrap();
    assert_eq!(leases.len(), 2);
    assert_eq!(leases[1].name.as_deref(), Some("tablet"));
    // The leases are remembered, the ARP table is not.
    assert!(leases.iter().all(|device| device.seen_ago.is_none()));
    assert!(arp.iter().all(|device| device.seen_ago == Some(0)));
    let pihole = built_in("pihole").unwrap();
    let flags: Vec<bool> = pihole
        .reads
        .iter()
        .filter_map(|read| {
            Some((
                read.path.ends_with("/leases"),
                read.devices.as_ref()?.remembered,
            ))
        })
        .map(|(lease, remembered)| lease == remembered)
        .collect();
    assert_eq!(flags, [true, true]);
    assert!(devices_from(&pf.reads[2], &serde_json::json!({"code": 403})).is_err());
}

/// The firewall itself and the bytes on its line to the internet, from a
/// real OPNsense 26.7 in a virtual machine on 2026-12-24 with one invented
/// device behind it.
#[test]
fn opnsense_is_the_router_on_the_map_and_counts_the_internet_line() {
    use bottleship::integrations::devices::{Kind, OwnRouter, merge};
    use bottleship::integrations::{devices_from, joined};
    let integration = built_in("opnsense").unwrap();
    let shape = |read: usize| integration.reads[read].devices.as_ref().unwrap();
    let arp = recorded("opnsense-26-arp.json");
    let traffic = recorded("opnsense-26-traffic.json");
    let mut own = OwnRouter::default();
    // The ARP table lists the firewall's own two ports among the devices.
    let mut found = devices_from(&integration.reads[2], &arp).unwrap();
    assert_eq!(found.len(), 5);
    // The WAN's counters, written as text under names with spaces.
    let line = devices_from(&integration.reads[5], &traffic).unwrap();
    assert_eq!(line.len(), 1, "only the interface listed as wan");
    assert_eq!(line[0].now.down_total, Some(8_214_944));
    assert_eq!(line[0].now.up_total, Some(67_395));
    found.extend(own.take(shape(5), line));
    // The ARP entries that never run out, each with the interface it is on
    // beside it: the firewall's own ports. The only one on `lan` is the
    // router.
    let ports = &integration.reads[6];
    let mut own_rows = arp.clone();
    joined(&mut own_rows, ports, ports.join.as_ref().unwrap(), &traffic);
    let ports = own.take(shape(6), devices_from(ports, &own_rows).unwrap());
    assert_eq!(ports.len(), 1);
    assert_eq!(ports[0].mac, "52:54:00:cc:00:01");
    assert_eq!(ports[0].kind, Some(Kind::Router));
    for device in ports {
        merge(&mut found, device);
    }
    let about = serde_json::json!({"name": "attic-firewall.internal",
        "versions": ["OPNsense 26.7-amd64", "FreeBSD 15.1-RELEASE-p1"]});
    let about = devices_from(&integration.reads[7], &about).unwrap();
    for device in own.take(shape(7), about) {
        merge(&mut found, device);
    }
    own.settle(&mut found);
    // The firewall once; the device behind it, and what is on the WAN side
    // (its own port there too: nothing is taken off the list on a guess).
    let macs: Vec<&str> = found.iter().map(|device| device.mac.as_str()).collect();
    assert_eq!(
        macs,
        vec![
            "52:54:00:cc:00:01",
            "52:54:00:dd:01:02",
            "52:54:00:cc:00:02",
            "52:55:0a:00:02:02",
            "52:55:0a:00:02:64"
        ]
    );
    let router = &found[0];
    assert_eq!(router.name.as_deref(), Some("attic-firewall.internal"));
    assert_eq!(router.now.firmware.as_deref(), Some("OPNsense 26.7-amd64"));
    assert_eq!(router.now.down_total, Some(8_214_944));
    // Nothing is said to hang off the firewall: OPNsense doesn't know.
    assert!(found.iter().all(|device| device.uplink.is_none()));
    // The open map asks for the counters and the ports only.
    let lean = bottleship::network::live::for_rates(&integration);
    assert_eq!(lean.reads.len(), 2);
    // The same firewall after two devices were given fixed entries on the
    // home network (recorded the same day): they look exactly like the
    // firewall's own port, so none is called the router, and all stay.
    let fixed = recorded("opnsense-26-arp-fixed.json");
    let mut own = OwnRouter::default();
    let mut found = devices_from(&integration.reads[2], &fixed).unwrap();
    assert_eq!(found.len(), 7);
    let ports = &integration.reads[6];
    let mut own_rows = fixed.clone();
    joined(&mut own_rows, ports, ports.join.as_ref().unwrap(), &traffic);
    let ports = own.take(shape(6), devices_from(ports, &own_rows).unwrap());
    assert!(ports.is_empty(), "three entries that never run out on lan");
    own.settle(&mut found);
    assert_eq!(found.len(), 7);
    assert!(found.iter().all(|device| device.kind.is_none()));
}

/// The leases of a real OPNsense 26.7 (a VM; its LAN clients were DHCP
/// requests sent by a script, with made-up addresses), from Kea and from
/// Dnsmasq, and its ARP table.
#[test]
fn opnsense_dhcp_leases_become_devices_with_their_names_and_makers() {
    use bottleship::integrations::devices_from;
    let opn = built_in("opnsense").unwrap();
    assert_eq!(opn.reads[3].path, "/api/kea/leases4/search");
    assert_eq!(opn.reads[4].path, "/api/dnsmasq/leases/search");
    let kea = devices_from(&opn.reads[3], &recorded("opnsense-kea-leases.json")).unwrap();
    assert_eq!(kea.len(), 2);
    assert_eq!(kea[0].mac, "00:11:32:aa:bb:cc");
    assert_eq!(kea[0].name.as_deref(), Some("nas"));
    assert_eq!(kea[0].ips[0].to_string(), "192.168.1.100");
    assert_eq!(kea[0].maker.as_deref(), Some("Synology Incorporated"));
    // A client that sent no name: Kea answers "", Dnsmasq "*"; neither is one.
    assert_eq!(kea[1].name, None);
    let dnsmasq = devices_from(&opn.reads[4], &recorded("opnsense-dnsmasq-leases.json")).unwrap();
    let names: Vec<Option<&str>> = dnsmasq.iter().map(|d| d.name.as_deref()).collect();
    assert_eq!(dnsmasq.len(), 3);
    assert!(names.contains(&Some("printer")) && names.contains(&Some("living-room-tv")));
    assert!(names.contains(&None) && !names.contains(&Some("*")));
    let arp = devices_from(&opn.reads[2], &recorded("opnsense-arp-26-7.json")).unwrap();
    assert_eq!(arp.len(), 3);
    // A lease alone doesn't say the device is there; the ARP table does.
    assert!(kea.iter().chain(&dnsmasq).all(|d| d.seen_ago.is_none()));
    assert!(arp.iter().all(|d| d.seen_ago == Some(0)));
}

/// A pretend OPNsense: its two status calls always answer; the ARP table only
/// when the key may read it (else 403, like a user without that right).
async fn pretend_opnsense(
    arp_allowed: bool,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    let arp = std::fs::read_to_string(format!(
        "{}/tests/data/integrations/opnsense-arp.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    pretend_app(move |request| {
        let json = "200 OK\r\nContent-Type: application/json".to_string();
        match request.1.split('?').next().unwrap_or("") {
            "/api/diagnostics/system/system_information" => (
                json,
                r#"{"name":"fw.example.lan","versions":["OPNsense 25.1"]}"#.to_string(),
            ),
            "/api/diagnostics/system/system_resources" => (
                json,
                r#"{"memory":{"total":4294967296,"used":1073741824}}"#.to_string(),
            ),
            "/api/diagnostics/interface/search_arp/" if arp_allowed => (json, arp.clone()),
            _ => (
                "403 Forbidden".into(),
                r#"{"status":403,"message":"Forbidden"}"#.to_string(),
            ),
        }
    })
    .await
}

#[tokio::test]
async fn an_opnsense_key_without_the_arp_right_still_shows_its_numbers_and_with_it_adds_devices() {
    use bottleship::integrations::run_all;
    let integration = built_in("opnsense").unwrap();
    for arp_allowed in [false, true] {
        let (address, seen) = pretend_opnsense(arp_allowed).await;
        let found = run_all(
            &integration,
            &target(&address),
            Some("apikey:apisecret"),
            RECORDED_AT,
            None,
        )
        .await
        .unwrap();
        // The connection works either way (an older key keeps working).
        assert!(!found.lines.is_empty(), "{arp_allowed}");
        assert_eq!(found.devices.len(), if arp_allowed { 3 } else { 0 });
        // Only reads, only the three paths.
        let seen = seen.lock().unwrap().clone();
        assert!(seen.iter().all(|request| request.0 == "GET"));
        assert!(seen.iter().any(|request| {
            request
                .1
                .starts_with("/api/diagnostics/interface/search_arp")
        }));
    }
}

/// The router itself and the bytes on its line to the internet, from a
/// real RouterOS 7.25.3 (CHR) in a virtual machine on 2026-12-24, as a
/// user with `read,api,rest-api`, with one invented device behind it.
#[test]
fn mikrotik_is_the_router_on_the_map_and_counts_the_internet_line() {
    use bottleship::integrations::devices::{Kind, OwnRouter, merge};
    use bottleship::integrations::{devices_from, joined};
    let integration = built_in("mikrotik").unwrap();
    let shape = |read: usize| integration.reads[read].devices.as_ref().unwrap();
    let interfaces = recorded("mikrotik-7-interface.json");
    let members = recorded("mikrotik-7-interface-list-member.json");
    let mut own = OwnRouter::default();
    // The device with a lease, which the ARP table lists too.
    let leases = recorded("mikrotik-7-ip-dhcp-server-lease.json");
    let mut found = own.take(
        shape(1),
        devices_from(&integration.reads[1], &leases).unwrap(),
    );
    assert_eq!(found.len(), 1);
    for device in devices_from(&integration.reads[2], &recorded("mikrotik-7-ip-arp.json")).unwrap()
    {
        merge(&mut found, device);
    }
    // The interface in the list LAN is the router, with its hardware
    // address from the list of interfaces beside it.
    let lan = &integration.reads[3];
    let mut rows = members.clone();
    joined(&mut rows, lan, lan.join.as_ref().unwrap(), &interfaces);
    let router = own.take(shape(3), devices_from(lan, &rows).unwrap());
    assert_eq!(router.len(), 1);
    assert_eq!(router[0].mac, "52:54:00:ee:00:02");
    assert_eq!(router[0].kind, Some(Kind::Router));
    found.extend(router);
    // The interface in the list WAN is the line to the internet; RouterOS
    // writes its counters and its yes and no as text.
    let wan = &integration.reads[4];
    let mut rows = members.clone();
    joined(&mut rows, wan, wan.join.as_ref().unwrap(), &interfaces);
    let line = devices_from(wan, &rows).unwrap();
    assert_eq!(line.len(), 1);
    assert_eq!(line[0].now.internet, Some(true));
    assert_eq!(line[0].now.down_total, Some(66_108));
    assert_eq!(line[0].now.up_total, Some(22_127));
    found.extend(own.take(shape(4), line));
    let name = serde_json::json!({"name": "attic-mikrotik"});
    for device in own.take(
        shape(5),
        devices_from(&integration.reads[5], &name).unwrap(),
    ) {
        merge(&mut found, device);
    }
    own.settle(&mut found);
    let router = found
        .iter()
        .find(|device| device.kind == Some(Kind::Router))
        .unwrap();
    assert_eq!(router.name.as_deref(), Some("attic-mikrotik"));
    assert_eq!(router.now.down_total, Some(66_108));
    assert_eq!(router.now.counts_line, Some(true));
    assert!(found.iter().all(|device| !device.mac.is_empty()));
    // The device with a lease hangs off the router; the neighbours on the
    // internet side hang off nothing.
    let by = |mac: &str| found.iter().find(|device| device.mac == mac).unwrap();
    assert_eq!(
        by("52:54:00:ff:01:02").uplink.as_deref(),
        Some("52:54:00:ee:00:02")
    );
    assert_eq!(by("52:55:0a:00:02:02").uplink, None);
    // Two interfaces in the list LAN: which is the router isn't known,
    // so none is.
    let mut two = members.clone();
    two.as_array_mut()
        .unwrap()
        .push(serde_json::json!({"interface": "ether1", "list": "LAN"}));
    joined(&mut two, lan, lan.join.as_ref().unwrap(), &interfaces);
    let none = OwnRouter::default().take(shape(3), devices_from(lan, &two).unwrap());
    assert!(none.is_empty());
    // The open map asks for the two lists only.
    let lean = bottleship::network::live::for_rates(&integration);
    assert_eq!(lean.reads.len(), 2);
}

/// pfSense as the router, with the bytes on its line to the internet. The
/// answer has the field names of the REST API package's own source
/// (InterfaceStats, SystemHostname) and made-up values: not a real firewall.
#[test]
fn pfsense_is_the_router_on_the_map_and_counts_the_internet_line() {
    use bottleship::integrations::devices::{Kind, OwnRouter, merge};
    use bottleship::integrations::devices_from;
    let integration = built_in("pfsense").unwrap();
    let shape = |read: usize| integration.reads[read].devices.as_ref().unwrap();
    let interfaces = serde_json::json!({"code": 200, "status": "ok", "data": [
        {"name": "wan", "descr": "WAN", "hwif": "igb0", "macaddr": "02:00:00:00:0a:01",
         "status": "up", "inbytes": 8214944, "outbytes": 67395},
        {"name": "lan", "descr": "LAN", "hwif": "igb1", "macaddr": "02:00:00:00:0a:02",
         "status": "up", "inbytes": 90212, "outbytes": 8271734},
        {"name": "opt1", "descr": "GUESTS", "hwif": "igb1.30", "macaddr": "02:00:00:00:0a:02",
         "status": "up", "inbytes": 5, "outbytes": 7}]});
    // The ARP table lists the firewall's own ports beside the television.
    let arp = serde_json::json!({"data": [
        {"mac_address": "02:00:00:00:0a:01", "ip_address": "203.0.113.20"},
        {"mac_address": "02:00:00:00:0a:02", "ip_address": "192.168.1.1"},
        {"mac_address": "02:00:00:00:0b:09", "ip_address": "192.168.1.40",
         "hostname": "living-room-tv"}]});
    let mut own = OwnRouter::default();
    let mut found = devices_from(&integration.reads[2], &arp).unwrap();
    assert_eq!(found.len(), 3);
    let ports = own.take(
        shape(4),
        devices_from(&integration.reads[4], &interfaces).unwrap(),
    );
    assert_eq!(ports.len(), 1, "the port of the home network is the router");
    assert_eq!(ports[0].kind, Some(Kind::Router));
    for device in ports {
        merge(&mut found, device);
    }
    let line = devices_from(&integration.reads[5], &interfaces).unwrap();
    assert_eq!(line.len(), 1, "only the interface named wan");
    found.extend(own.take(shape(5), line));
    let name = serde_json::json!({"data": {"hostname": "attic-firewall", "domain": "home.arpa"}});
    for device in own.take(
        shape(6),
        devices_from(&integration.reads[6], &name).unwrap(),
    ) {
        merge(&mut found, device);
    }
    own.settle(&mut found);
    // The firewall once (its WAN port is no device; a VLAN on the home
    // network's port has the same address and changes nothing), and the
    // television.
    let macs: Vec<&str> = found.iter().map(|device| device.mac.as_str()).collect();
    assert_eq!(macs, vec!["02:00:00:00:0a:02", "02:00:00:00:0b:09"]);
    let router = &found[0];
    assert_eq!(router.kind, Some(Kind::Router));
    assert_eq!(router.name.as_deref(), Some("attic-firewall"));
    assert_eq!(router.now.down_total, Some(8_214_944));
    assert_eq!(router.now.up_total, Some(67_395));
    assert_eq!(router.now.counts_line, Some(true));
    // A key that may not read the interfaces: the read is skipped and the
    // map stays as it was.
    assert!(devices_from(&integration.reads[4], &serde_json::json!({"code": 403})).is_err());
    let lean = bottleship::network::live::for_rates(&integration);
    assert_eq!(lean.reads.len(), 2);
}

#[test]
fn mikrotik_leases_and_arp_become_checked_devices() {
    use bottleship::integrations::devices_from;
    // Hand-written from MikroTik's manual (the REST page and the lease and
    // ARP pages: field names, every value a string), not recorded from a
    // router.
    let integration = built_in("mikrotik").unwrap();
    assert!(bottleship::integrations::private_by_default("mikrotik"));
    // The lists, then four for the map: the router itself, its line to the
    // internet, its name and what it is.
    assert_eq!(integration.reads.len(), 7);
    assert!(
        integration.reads[1..]
            .iter()
            .all(|read| read.optional && read.lines.is_empty())
    );
    assert_eq!(
        shown_read("mikrotik", 0, &recorded("mikrotik-resource.json")),
        [pair("7.16 (stable)", "RB5009UG+S+")]
    );
    let leases = devices_from(&integration.reads[1], &recorded("mikrotik-leases.json")).unwrap();
    // Only leases a client is using: not a reservation nobody holds, not an
    // offer nobody took.
    let macs: Vec<&str> = leases.iter().map(|d| d.mac.as_str()).collect();
    assert_eq!(macs, ["02:00:00:cc:00:01", "02:00:00:cc:00:02"]);
    assert_eq!(leases[0].name.as_deref(), Some("laptop"));
    assert_eq!(leases[0].ips[0].to_string(), "192.168.88.20");
    assert_eq!(leases[1].name, None);
    // Each counts from when the router last heard the client.
    assert_eq!(
        leases.iter().map(|d| d.seen_ago).collect::<Vec<_>>(),
        [Some(60), Some(180)]
    );
    let arp = devices_from(&integration.reads[2], &recorded("mikrotik-arp.json")).unwrap();
    // The entry with no hardware address (still asking) makes no device.
    let macs: Vec<&str> = arp.iter().map(|d| d.mac.as_str()).collect();
    assert_eq!(macs, ["02:00:00:cc:00:01", "02:00:00:cc:00:05"]);
    // Something that isn't a list (an empty answer, a page) is an error.
    for read in &integration.reads[1..3] {
        assert!(devices_from(read, &serde_json::json!("nope")).is_err());
    }
}

/// A pretend MikroTik: reads need the right Basic login, and the leases only
/// when the user may read them (else 403, like a group without that policy).
async fn pretend_mikrotik(
    leases_allowed: bool,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    let read = |name: &str| {
        std::fs::read_to_string(format!(
            "{}/tests/data/integrations/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let (resource, leases, arp) = (
        read("mikrotik-resource.json"),
        read("mikrotik-leases.json"),
        read("mikrotik-arp.json"),
    );
    pretend_app(move |request| {
        let json = "200 OK\r\nContent-Type: application/json".to_string();
        // monitoring:secret
        if header(request, "authorization") != Some("Basic bW9uaXRvcmluZzpzZWNyZXQ=") {
            return (
                "401 Unauthorized".into(),
                r#"{"error":401,"message":"Unauthorized"}"#.into(),
            );
        }
        match request.1.as_str() {
            "/rest/system/resource" => (json, resource.clone()),
            "/rest/ip/dhcp-server/lease" if leases_allowed => (json, leases.clone()),
            "/rest/ip/arp" => (json, arp.clone()),
            _ => (
                "403 Forbidden".into(),
                r#"{"error":403,"message":"Forbidden"}"#.into(),
            ),
        }
    })
    .await
}

#[tokio::test]
async fn a_mikrotik_read_user_shows_its_version_and_adds_devices_from_leases_and_arp() {
    use bottleship::integrations::run_all;
    let integration = built_in("mikrotik").unwrap();
    for leases_allowed in [true, false] {
        let (address, seen) = pretend_mikrotik(leases_allowed).await;
        let found = run_all(
            &integration,
            &target(&address),
            Some("monitoring:secret"),
            RECORDED_AT,
            None,
        )
        .await
        .unwrap();
        assert_eq!(found.lines.len(), 1, "{leases_allowed}");
        // One device per hardware address, however many lists name it.
        let mut macs: Vec<&str> = found.devices.iter().map(|d| d.mac.as_str()).collect();
        macs.sort_unstable();
        let wanted: &[&str] = if leases_allowed {
            &[
                "02:00:00:cc:00:01",
                "02:00:00:cc:00:02",
                "02:00:00:cc:00:05",
            ]
        } else {
            &["02:00:00:cc:00:01", "02:00:00:cc:00:05"]
        };
        assert_eq!(macs, wanted, "{leases_allowed}");
        // The name a lease knows reaches the device the ARP table also lists.
        let laptop = found
            .devices
            .iter()
            .find(|d| d.mac == "02:00:00:cc:00:01")
            .unwrap();
        assert_eq!(
            laptop.name.as_deref(),
            if leases_allowed { Some("laptop") } else { None }
        );
        let seen = seen.lock().unwrap().clone();
        assert!(seen.iter().all(|request| request.0 == "GET"));
    }
    // A wrong login fails the connection.
    let (address, _) = pretend_mikrotik(true).await;
    let failed = bottleship::integrations::run_all(
        &integration,
        &target(&address),
        Some("monitoring:wrong"),
        RECORDED_AT,
        None,
    )
    .await;
    assert!(failed.is_err());
}

/// 0.0.6: FreshRSS, read through its Google Reader-compatible API. The three
/// answers in tests/data are recorded from a real FreshRSS (edge, 2026-12-21)
/// with two public feeds added to the three it started with; the feeds
/// themselves answered, the articles are whatever they held that day.
#[test]
fn freshrss_shows_unread_feeds_and_the_newest_articles() {
    let counts = recorded("freshrss-unread-count.json");
    let feeds = recorded("freshrss-subscription-list.json");
    let stream = recorded("freshrss-stream.json");
    // The total is the "reading list" row, not a feed's or a folder's.
    assert_eq!(
        shown_read("freshrss", 0, &counts),
        [pair("40", "Unread articles")]
    );
    // Three of the five feeds hold something unread.
    assert_eq!(
        shown_read("freshrss", 1, &counts),
        [pair("3", "Feeds with something new")]
    );
    assert_eq!(shown_read("freshrss", 2, &feeds), [pair("5", "Feeds")]);
    assert_eq!(
        shown_read("freshrss", 3, &stream),
        [
            pair(
                "docs: add Claes Norin to CREDITS.md (#9861)",
                "FreshRSS commits"
            ),
            pair(
                "i18n(sv): add Swedish translation (#9860)",
                "FreshRSS commits"
            ),
            pair("PHPStan: remove dead code (#9858)", "FreshRSS commits"),
        ]
    );
    // What people read is theirs: a new tile starts admins-only.
    assert!(bottleship::integrations::private_by_default("freshrss"));
}

/// FreshRSS signs in with the user and API password (0.0.6): a form post to
/// `ClientLogin`, a text answer, the `Auth=` line sent as `GoogleLogin auth=`
/// on every read. The fake app answers as the real one does (recorded
/// 2026-12-21: `SID=`, `LSID=null`, `Auth=` lines; 401 for a wrong password).
fn freshrss_app() -> (
    impl Fn(&Seen) -> (String, String) + Send + Sync + 'static,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    let logins = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = logins.clone();
    let app = move |request: &Seen| {
        let (counts, feeds, stream) = (
            recorded_text("freshrss-unread-count.json"),
            recorded_text("freshrss-subscription-list.json"),
            recorded_text("freshrss-stream.json"),
        );
        if request.1 == "/api/greader.php/accounts/ClientLogin" {
            return if request.3 == "Email=admin&Passwd=Api%20pass%261" {
                // A new token each time, as a changed API password would give.
                let number = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                (
                    "200 OK".to_string(),
                    format!("SID=admin/tok{number}\nLSID=null\nAuth=admin/tok{number}\n"),
                )
            } else {
                ("401 Unauthorized".to_string(), "Unauthorized!".to_string())
            };
        }
        let number = count.load(std::sync::atomic::Ordering::SeqCst);
        if header(request, "authorization")
            != Some(format!("GoogleLogin auth=admin/tok{number}").as_str())
        {
            return ("401 Unauthorized".to_string(), "Unauthorized!".to_string());
        }
        let reply = match request.1.as_str() {
            path if path.starts_with("/api/greader.php/reader/api/0/unread-count") => counts,
            path if path.starts_with("/api/greader.php/reader/api/0/subscription/list") => feeds,
            path if path.starts_with("/api/greader.php/reader/api/0/stream/contents") => stream,
            _ => return ("404 Not Found".to_string(), String::new()),
        };
        ("200 OK".to_string(), reply)
    };
    (app, logins)
}

#[tokio::test]
async fn freshrss_signs_in_with_its_api_password_and_sends_the_token_it_is_given() {
    let (app, logins) = freshrss_app();
    let (address, seen) = pretend_app(app).await;
    let integration = built_in("freshrss").unwrap();
    // A password with characters a form must encode.
    let lines = bottleship::integrations::run(
        &integration,
        &target(&address),
        Some("admin:Api pass&1"),
        RECORDED_AT,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&lines)[..3],
        [
            pair("40", "Unread articles"),
            pair("3", "Feeds with something new"),
            pair("5", "Feeds"),
        ]
    );
    assert_eq!(texts(&lines).len(), 6);
    let seen = seen.lock().unwrap().clone();
    let login = &seen[0];
    assert_eq!(
        (login.0.as_str(), login.1.as_str()),
        ("POST", "/api/greader.php/accounts/ClientLogin")
    );
    assert_eq!(
        header(login, "content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(login.3, "Email=admin&Passwd=Api%20pass%261");
    // Every read after it carries the token, and no cookie; nothing is
    // asked at sign-out (FreshRSS has none).
    assert_eq!(seen.len(), 5);
    assert_eq!(logins.load(std::sync::atomic::Ordering::SeqCst), 1);
    for read in &seen[1..] {
        assert_eq!(
            header(read, "authorization"),
            Some("GoogleLogin auth=admin/tok1")
        );
        assert_eq!(header(read, "cookie"), None);
    }
}

#[tokio::test]
async fn freshrss_with_a_wrong_password_is_refused_and_nothing_is_read() {
    use bottleship::widgets::Problem;
    let integration = built_in("freshrss").unwrap();
    let (app, _) = freshrss_app();
    let (address, seen) = pretend_app(app).await;
    let refused = bottleship::integrations::run(
        &integration,
        &target(&address),
        Some("admin:the wrong one"),
        RECORDED_AT,
    )
    .await;
    assert_eq!(refused, Err(Problem::Refused));
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "no read after a refused sign-in"
    );
    // A 200 that holds no `Auth=` line is refused too, and so is a token
    // that would break the header.
    for reply in ["SID=x\nLSID=null\n", "Auth=two words\n", "Auth=\n"] {
        let (address, _) = pretend_app(move |_| ("200 OK".into(), reply.into())).await;
        let refused = bottleship::integrations::run(
            &integration,
            &target(&address),
            Some("admin:x"),
            RECORDED_AT,
        )
        .await;
        assert_eq!(refused, Err(Problem::Refused), "{reply:?}");
    }
    // No colon: not a user and an API password.
    let (address, _) = pretend_app(|_| ("200 OK".into(), String::new())).await;
    let no_key =
        bottleship::integrations::run(&integration, &target(&address), Some("nocolon"), 0).await;
    assert_eq!(no_key, Err(Problem::NoKey));
}

#[tokio::test]
async fn freshrss_signs_in_again_on_the_next_look_and_a_token_it_stops_accepting_is_refused() {
    use bottleship::widgets::Problem;
    let integration = built_in("freshrss").unwrap();
    // A token FreshRSS no longer accepts (the API password was changed
    // between sign-in and read): the read is refused, not retried in a loop.
    let (address, seen) = pretend_app(|request| {
        if request.1 == "/api/greader.php/accounts/ClientLogin" {
            ("200 OK".into(), "Auth=admin/old\n".into())
        } else {
            ("401 Unauthorized".into(), "Unauthorized!".into())
        }
    })
    .await;
    let refused = bottleship::integrations::run(
        &integration,
        &target(&address),
        Some("admin:Api pass&1"),
        RECORDED_AT,
    )
    .await;
    assert_eq!(refused, Err(Problem::Refused));
    let signed_in = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|request| request.1 == "/api/greader.php/accounts/ClientLogin")
        .count();
    assert_eq!(signed_in, 1, "one sign-in, never a loop");
    // The next look signs in again and gets a fresh token.
    let (app, logins) = freshrss_app();
    let (address, _) = pretend_app(app).await;
    for round in 1..=2 {
        let lines = bottleship::integrations::run(
            &integration,
            &target(&address),
            Some("admin:Api pass&1"),
            RECORDED_AT,
        )
        .await
        .unwrap();
        assert_eq!(texts(&lines)[0], pair("40", "Unread articles"));
        assert_eq!(logins.load(std::sync::atomic::Ordering::SeqCst), round);
    }
}

// Omada (#590). The answers are made up after the controller's own API
// description (5.15); no real switch or access point was read.
async fn pretend_omada() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_omada_saying(None).await
}

/// With `clients`, that is all the client list answers.
async fn pretend_omada_saying(
    clients: Option<&'static str>,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Seen>>>) {
    pretend_app(move |request| {
        let ok = |body: &str| ("200 OK".to_string(), body.to_string());
        let signed_in = header(request, "authorization") == Some("AccessToken=AT-made-up-token");
        match request.1.as_str() {
            "/api/info" => ok(r#"{"errorCode":0,"result":{"omadacId":"0mada1d"}}"#),
            "/openapi/authorize/token?grant_type=client_credentials" => {
                if request.3.contains("\"client_secret\":\"s3cretFromOmada\"") {
                    ok(r#"{"errorCode":0,"result":{"accessToken":"AT-made-up-token"}}"#)
                } else {
                    ok(r#"{"errorCode":-44106,"msg":"The Client Id Or Client Secret is Invalid."}"#)
                }
            }
            "/openapi/v1/0mada1d/sites?page=1&pageSize=1" if signed_in => ok(
                r#"{"errorCode":0,"result":{"data":[{"siteId":"s1te","name":"Default"}]}}"#,
            ),
            "/openapi/v1/0mada1d/sites/s1te/devices?page=1&pageSize=1000" if signed_in => ok(
                r#"{"errorCode":0,"result":{"data":[
                {"mac":"24-5A-4C-00-00-01","name":"Gateway","type":"gateway","ip":"192.168.1.1","status":1},
                {"mac":"24-5A-4C-00-00-02","name":"Hall AP","type":"ap","ip":"192.168.1.5","status":1,"uplinkDeviceMac":"24-5A-4C-00-00-01"},
                {"mac":"24-5A-4C-00-00-03","name":"Unplugged","type":"switch","status":0}]}}"#,
            ),
            "/openapi/v1/0mada1d/sites/s1te/clients?page=1&pageSize=1000"
                if signed_in && clients.is_some() =>
            {
                ok(clients.unwrap_or_default())
            }
            "/openapi/v1/0mada1d/sites/s1te/clients?page=1&pageSize=1000" if signed_in => ok(
                r#"{"errorCode":0,"result":{"data":[
                {"mac":"3C-22-FB-12-34-56","name":"3C-22-FB-12-34-56","ip":"192.168.1.23","wireless":true,"apMac":"24-5A-4C-00-00-02","rssi":-61},
                {"mac":"3C-22-FB-12-34-57","name":"desk","ip":"192.168.1.24","wireless":false,"gatewayMac":"24-5A-4C-00-00-01"}]}}"#,
            ),
            _ => ("404 Not Found".into(), String::new()),
        }
    })
    .await
}

#[tokio::test]
async fn an_omada_controller_gives_its_gear_and_clients() {
    use bottleship::integrations::devices::Kind;
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    let integration = built_in("omada").unwrap();
    let (address, seen) = pretend_omada().await;
    let found = run_all(
        &integration,
        &target(&address),
        Some("cl1ent:s3cretFromOmada"),
        RECORDED_AT,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        texts(&found.lines),
        vec![
            ("2".to_string(), "Omada devices".to_string()),
            ("2".to_string(), "Clients connected".to_string()),
        ]
    );
    let by = |mac: &str| found.devices.iter().find(|d| d.mac == mac).unwrap();
    assert_eq!(found.devices.len(), 4);
    assert_eq!(by("24:5a:4c:00:00:01").kind, Some(Kind::Router));
    let phone = by("3c:22:fb:12:34:56");
    assert_eq!((phone.name.as_deref(), phone.signal), (None, Some(-61)));
    assert_eq!(phone.uplink.as_deref(), Some("24:5a:4c:00:00:02"));
    let desk = by("3c:22:fb:12:34:57");
    assert_eq!(desk.kind, Some(Kind::Wired));
    assert_eq!(desk.uplink.as_deref(), Some("24:5a:4c:00:00:01"));
    // The one POST is the sign-in; everything else only reads.
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.iter().filter(|s| s.0 != "GET").count(), 1);
    let (address, _) = pretend_omada().await;
    let wrong = run_all(
        &integration,
        &target(&address),
        Some("cl1ent:wr0ng"),
        RECORDED_AT,
        None,
    )
    .await;
    assert_eq!(wrong.unwrap_err(), Problem::Refused);
}

#[tokio::test]
async fn an_omada_error_inside_a_200_is_not_an_empty_network() {
    use bottleship::integrations::run_all;
    use bottleship::widgets::Problem;
    let integration = built_in("omada").unwrap();
    for (answer, problem) in [
        (
            r#"{"errorCode":-1005,"msg":"Operation forbidden."}"#,
            Problem::Refused,
        ),
        (
            r#"{"errorCode":-44112,"result":{"data":[]}}"#,
            Problem::Refused,
        ),
        (
            r#"{"errorCode":-1001,"result":{"data":[]}}"#,
            Problem::Unreadable,
        ),
    ] {
        let (address, _) = pretend_omada_saying(Some(answer)).await;
        let found = run_all(
            &integration,
            &target(&address),
            Some("cl1ent:s3cretFromOmada"),
            RECORDED_AT,
            None,
        )
        .await;
        assert_eq!(found.unwrap_err(), problem, "{answer}");
    }
}

/// 0.0.6: the shapes a real Prometheus 3 and Grafana 13 answered on
/// 2026-12-22, with invented targets.
#[test]
fn prometheus_and_grafana_say_what_is_up_and_firing() {
    let up = serde_json::json!({"status": "success", "data": {"resultType": "vector", "result": [
        {"metric": {"instance": "nas:9100"}, "value": [1_797_946_795.716, "1"]},
        {"metric": {"instance": "desk:9100"}, "value": [1_797_946_795.716, "1"]},
        {"metric": {"instance": "old:9100"}, "value": [1_797_946_795.716, "0"]},
    ]}});
    assert_eq!(shown_read("prometheus", 0, &up), [pair("2", "Targets up")]);
    assert_eq!(
        shown_read("prometheus", 1, &up),
        [pair("1", "Targets down")]
    );
    let alerts = serde_json::json!({"status": "success", "data": {"alerts": [
        {"state": "firing"}, {"state": "pending"},
    ]}});
    assert_eq!(
        shown_read("prometheus", 2, &alerts),
        [pair("1", "Alerts firing")]
    );
    let boards = serde_json::json!([{"uid": "homedash", "title": "Home lab"}]);
    assert_eq!(shown_read("grafana", 0, &boards), [pair("1", "Dashboards")]);
    assert_eq!(
        shown_read("grafana", 1, &serde_json::json!([])),
        [pair("0", "Alerts firing")]
    );
}

/// A made-up file whose line has a graph, with `extra` settings and `name` as
/// the word that may name it.
fn graphed(extra: &str, name: &str) -> Result<bottleship::integrations::Integration, String> {
    let name = serde_json::to_string(name).unwrap();
    let file = format!(
        r#"{{"format": 1, "key": "birds", "name": "Birds", "version": "1.0.0", "needs_key": false,
            "reads": [{{"path": "/q", "rows": "", "lines": [{{"main": ["bird"], "graph": "hours"{extra}}}]}}],
            "words": {{"bird": "{{name}}", "by_hour": {name}}}}}"#
    );
    bottleship::integrations::read(file.as_bytes()).map_err(|refused| format!("{refused:?}"))
}

#[test]
fn a_file_may_name_a_graph_and_set_its_scale() {
    let answer = serde_json::json!([{"name": "Wren", "hours": [0, 2, 5]}]);
    let drawn = |file: &bottleship::integrations::Integration| {
        lines_from(file, &file.reads[0], &answer, RECORDED_AT).unwrap()
    };
    // Without the settings: no name of its own, the usual scale.
    let plain = drawn(&graphed("", "Today, by hour").unwrap());
    assert_eq!(plain[0].graph, [0, 2, 5]);
    assert_eq!(
        (plain[0].graph_label.clone(), plain[0].graph_top),
        (None, None)
    );

    let set = drawn(
        &graphed(
            r#", "graph_name": "by_hour", "graph_least_top": 1"#,
            "Today, by hour",
        )
        .unwrap(),
    );
    assert_eq!(set[0].graph_label.as_deref(), Some("Today, by hour"));
    assert_eq!(set[0].graph_top, Some(1));
    // Both are kept with the line, and checked again as they are read.
    let kept = bottleship::widgets::to_stored(&set);
    assert_eq!(bottleship::widgets::from_stored(&kept), set);
    let odd = kept.replace(r#""graph_top":1"#, r#""graph_top":0"#);
    assert_eq!(bottleship::widgets::from_stored(&odd)[0].graph_top, None);

    // Refused: a name from the answer, too long, empty or missing; a scale
    // out of range; either one without a graph.
    let named = r#", "graph_name": "by_hour""#;
    assert!(graphed(named, &"n".repeat(60)).is_ok());
    for name in ["{name} today", "", "  ", "a\nb", &"n".repeat(61)] {
        assert!(graphed(named, name).is_err(), "{name:?}");
    }
    assert!(graphed(r#", "graph_name": "nowhere""#, "Hours").is_err());
    assert!(graphed(r#", "graph_least_top": 1000000000000"#, "Hours").is_ok());
    for top in ["0", "-1", "1.5", "1000000000001", "\"5\""] {
        let extra = format!(r#", "graph_least_top": {top}"#);
        assert!(graphed(&extra, "Hours").is_err(), "{top}");
    }
    let bare = r#"{"format": 1, "key": "birds", "name": "Birds", "version": "1.0.0", "needs_key": false,
        "reads": [{"path": "/q", "lines": [{"main": ["n"], "graph_least_top": 1}]}],
        "words": {"n": "Birds"}}"#;
    assert!(bottleship::integrations::read(bare.as_bytes()).is_err());
}

//! Suricata's alerts (step 50, `f143`). Suricata runs in its own container
//! with the capture rights; Ghostship gains none. It only reads Suricata's
//! EVE log (`GHOSTSHIP_SURICATA_EVE`) through a read-only mount, and only if
//! the host's own `GHOSTSHIP_ALLOW` has `suricata` (Bottleship can't turn it
//! on, off, or change the path).
//!
//! Every line is treated as hostile:
//! - a line over [`MAX_LINE`] is skipped and counted, never parsed;
//! - the `event_type` is looked at first, and anything but `alert`,
//!   `anomaly` and `stats` is dropped unread (DNS, web, TLS, flows...);
//! - the rest is parsed as JSON (`serde_json`'s nesting limit of 128) into
//!   only the fields kept: time, rule id and name, category, severity,
//!   protocol, addresses and ports, interface. Payloads and packets are
//!   never read into anything;
//! - text is cut to [`MAX_SECURITY_TEXT`] characters with control and
//!   invisible characters taken out (it is escaped where it is shown).
//!
//! Repeats are grouped: the same rule from the same source address within
//! an hour of the first is counted, not sent again; the count goes in the
//! first report after that hour is up. At most
//! [`SECURITY_EVENTS_A_MINUTE`] alerts go to Bottleship a minute; past that
//! only a count ("N more"). While Bottleship is away, alerts and "Suricata
//! stopped" go in the summary of time away instead (`f118`).

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ghostship_proto::{
    FromGhostship, MAX_SECURITY_EVENTS, MAX_SECURITY_REPEATS, MAX_SECURITY_TEXT,
    SECURITY_EVENTS_A_MINUTE, SECURITY_REPORT_SECONDS, SURICATA_STOPPED_SECONDS, SecurityEvent,
    SecurityKind, SecurityRepeat, SecurityReport, SuricataHealth,
};
use serde::Deserialize;

/// The longest line read; longer ones are skipped and counted.
pub const MAX_LINE: usize = 16 * 1024;
/// The most bytes read from the log each look (the rest waits for the
/// next), so a flood can't keep Ghostship busy.
const READ_A_LOOK: u64 = 8 * 1024 * 1024;
/// Behind by more than this, reading jumps to the end of the log and counts
/// what it skipped (so it never spends hours on old alerts).
const MAX_BEHIND: u64 = 64 * 1024 * 1024;
/// The same rule from the same address within this long is a repeat.
const GROUP_SECONDS: i64 = 60 * 60;
/// The most (rule, address) pairs remembered for grouping.
const MAX_GROUPS: usize = 10_000;
/// The most alerts waiting to be sent (past that, only counted).
const MAX_WAITING: usize = 1000;
/// Health goes to Bottleship about this often (and at once when Suricata
/// stops or starts again).
const HEALTH_EVERY: i64 = 60;
/// What one report's alerts and repeats may take, in bytes, leaving room in
/// one message.
const REPORT_BUDGET: usize = 48 * 1024;

// ------------------------------------------------------------------ tailing

/// Follows one file like `tail -F`: from its end when Ghostship starts,
/// through rotation (a new file at the path) and truncation (it got
/// shorter). The file is opened inside its folder by name only, never
/// through a link, so only that one folder's contents are trusted to be
/// Suricata's.
///
/// A known limit: a file emptied and then written past where reading had
/// got to, between two looks (10 seconds), isn't noticed as emptied; the
/// lines before that point are missed. The guide rotates by renaming, which
/// is always noticed.
pub struct Tail {
    folder_path: PathBuf,
    name: std::ffi::OsString,
    /// The folder, opened once.
    folder: Option<std::os::fd::OwnedFd>,
    file: Option<std::fs::File>,
    /// The open file's device and inode.
    id: (u64, u64),
    /// Where reading has got to in it.
    at: u64,
    /// A line not yet ended.
    partial: Vec<u8>,
    /// The line being read is over [`MAX_LINE`]: skipped to its end.
    skipping: bool,
    /// Lines skipped for being too long, not yet reported.
    pub too_long: u32,
    /// Bytes jumped over since reading started, because reading fell more
    /// than [`MAX_BEHIND`] behind.
    pub skipped_bytes: u64,
    /// Opened before (later files are read from their start).
    opened_once: bool,
}

impl Tail {
    pub fn new(path: &Path) -> Self {
        Self {
            folder_path: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            name: path.file_name().map(ToOwned::to_owned).unwrap_or_default(),
            folder: None,
            file: None,
            id: (0, 0),
            at: 0,
            partial: Vec::new(),
            skipping: false,
            too_long: 0,
            skipped_bytes: 0,
            opened_once: false,
        }
    }

    fn folder(&mut self) -> Option<&std::os::fd::OwnedFd> {
        use rustix::fs::{Mode, OFlags};
        if self.folder.is_none() {
            self.folder = rustix::fs::open(
                &self.folder_path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .ok();
        }
        self.folder.as_ref()
    }

    /// The file by its name in the folder: never through a link (a link
    /// could point at Ghostship's own keys), never a pipe or device (it
    /// could hang). `PATH` only looks, without reading.
    fn open_name(&mut self, look_only: bool) -> Option<(std::fs::File, (u64, u64), u64)> {
        use rustix::fs::{Mode, OFlags};
        if self.name.is_empty() {
            return None;
        }
        let name = self.name.clone();
        let how = if look_only {
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC
        } else {
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
        };
        let fd = rustix::fs::openat(self.folder()?, &name, how, Mode::empty()).ok()?;
        let file = std::fs::File::from(fd);
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        Some((file, (meta.dev(), meta.ino()), meta.len()))
    }

    fn start(&mut self, file: std::fs::File, id: (u64, u64), len: u64) {
        // The first file is read from its end (no old alerts again); any
        // after it (rotated in) from its start.
        self.at = if self.opened_once { 0 } else { len };
        self.opened_once = true;
        self.file = Some(file);
        self.id = id;
        self.partial.clear();
        self.skipping = false;
    }

    /// Hands each new line since the last look to `each`, as it is found
    /// (none is kept here).
    pub fn read_lines(&mut self, each: &mut dyn FnMut(&[u8])) {
        let mut budget = READ_A_LOOK;
        if self.file.is_none() {
            match self.open_name(false) {
                Some((file, id, len)) => self.start(file, id, len),
                None => {
                    // Not there yet: whatever comes later is new.
                    self.opened_once = true;
                    return;
                }
            }
        }
        // The same file, shorter than where reading got to: truncated.
        let now_there = self.open_name(true).map(|(_, id, len)| (id, len));
        if let Some((id, len)) = now_there
            && id == self.id
            && len < self.at
        {
            self.at = 0;
            self.partial.clear();
            self.skipping = false;
        }
        self.catch_up();
        // Rotated: the old file to its very end first, then the new one
        // (if the old one needs more than this look, the next look goes on).
        if let Some((id, _)) = now_there
            && id != self.id
        {
            if !self.read_into(each, &mut budget) {
                return;
            }
            if let Some((file, id, len)) = self.open_name(false) {
                self.start(file, id, len);
            }
        }
        self.read_into(each, &mut budget);
    }

    /// Fallen more than [`MAX_BEHIND`] behind (a flood, or Ghostship
    /// stopped a long time): jumps to the end, and counts what it skipped.
    fn catch_up(&mut self) {
        let Some(len) = self
            .file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len())
        else {
            return;
        };
        let behind = len.saturating_sub(self.at);
        if behind > MAX_BEHIND {
            self.skipped_bytes = self.skipped_bytes.saturating_add(behind);
            self.at = len;
            self.partial.clear();
            self.skipping = false;
        }
    }

    /// Reads on, within the budget. True if it got to the end of the file.
    fn read_into(&mut self, each: &mut dyn FnMut(&[u8]), budget: &mut u64) -> bool {
        let Some(file) = &mut self.file else {
            return true;
        };
        if file.seek(SeekFrom::Start(self.at)).is_err() {
            return true;
        }
        let mut chunk = vec![0u8; 64 * 1024];
        while *budget > 0 {
            let most = usize::try_from((*budget).min(64 * 1024)).unwrap_or(64 * 1024);
            let read = match file.read(chunk.get_mut(..most).unwrap_or(&mut [])) {
                Ok(0) | Err(_) => return true,
                Ok(read) => read,
            };
            let read64 = u64::try_from(read).unwrap_or(0);
            self.at += read64;
            *budget = budget.saturating_sub(read64);
            for byte in chunk.get(..read).unwrap_or(&[]) {
                if *byte == b'\n' {
                    if self.skipping {
                        self.skipping = false;
                    } else if !self.partial.is_empty() {
                        each(&self.partial);
                        self.partial.clear();
                    }
                    continue;
                }
                if self.skipping {
                    continue;
                }
                if self.partial.len() >= MAX_LINE {
                    self.partial.clear();
                    self.skipping = true;
                    self.too_long = self.too_long.saturating_add(1);
                    continue;
                }
                self.partial.push(*byte);
            }
        }
        false
    }
}

// ------------------------------------------------------------------ parsing

/// What one line was.
#[derive(Debug, PartialEq)]
pub enum Line {
    Event(SecurityEvent),
    Stats(Box<Stats>),
    /// Another kind of record: dropped unread.
    Dropped,
    /// Not JSON Ghostship reads (broken, too deep, wrong types).
    Refused,
}

/// Counters from a `stats` line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub uptime: Option<u64>,
    pub packets: u64,
    pub kernel_drops: u64,
    pub capture_drops: u64,
    pub rules_loaded: Option<u64>,
    /// When the rules were last loaded (seconds since 1970).
    pub rules_loaded_at: Option<i64>,
}

#[derive(Deserialize)]
struct Eve {
    event_type: String,
    timestamp: Option<String>,
    proto: Option<String>,
    src_ip: Option<String>,
    src_port: Option<u64>,
    dest_ip: Option<String>,
    dest_port: Option<u64>,
    in_iface: Option<String>,
    alert: Option<EveAlert>,
    anomaly: Option<EveAnomaly>,
    stats: Option<EveStats>,
}

#[derive(Deserialize)]
struct EveAlert {
    signature_id: Option<u64>,
    signature: Option<String>,
    category: Option<String>,
    severity: Option<u64>,
}

#[derive(Deserialize)]
struct EveAnomaly {
    #[serde(rename = "type")]
    kind: Option<String>,
    event: Option<String>,
}

#[derive(Deserialize)]
struct EveStats {
    uptime: Option<u64>,
    capture: Option<EveCapture>,
    decoder: Option<EveDecoder>,
    detect: Option<EveDetect>,
}

#[derive(Deserialize)]
struct EveCapture {
    kernel_packets: Option<u64>,
    kernel_drops: Option<u64>,
    kernel_ifdrops: Option<u64>,
    errors: Option<u64>,
}

#[derive(Deserialize)]
struct EveDecoder {
    pkts: Option<u64>,
}

#[derive(Deserialize)]
struct EveDetect {
    engines: Option<Vec<EveEngine>>,
}

#[derive(Deserialize)]
struct EveEngine {
    rules_loaded: Option<u64>,
    last_reload: Option<String>,
}

/// The `event_type` as written, found without parsing the line, or `None`
/// if it can't be found that way. Only a first sieve: the kinds kept are
/// checked again once parsed.
fn event_type(line: &[u8]) -> Option<&[u8]> {
    const KEY: &[u8] = b"\"event_type\"";
    let at = line.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    let rest = line.get(at..)?;
    let rest = rest.get(rest.iter().position(|b| !b.is_ascii_whitespace())?..)?;
    let rest = rest.strip_prefix(b":")?;
    let rest = rest.get(rest.iter().position(|b| !b.is_ascii_whitespace())?..)?;
    let rest = rest.strip_prefix(b"\"")?;
    let end = rest.iter().position(|b| *b == b'"' || *b == b'\\')?;
    rest.get(..end)
}

const KEPT: [&[u8]; 3] = [b"alert", b"anomaly", b"stats"];

/// The deepest nesting read. EVE lines are a few levels deep; serde_json
/// skips the fields Ghostship doesn't keep without its own depth limit, so
/// this one is checked first.
const MAX_DEPTH: usize = 16;

/// Whether `[` and `{` nest deeper than [`MAX_DEPTH`] (outside strings).
fn too_deep(line: &[u8]) -> bool {
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for byte in line {
        if in_string {
            match (escaped, *byte) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return true;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

/// Plain text: no control or invisible characters, at most
/// [`MAX_SECURITY_TEXT`] characters.
pub fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !ghostship_proto::invisible(*c))
        .take(MAX_SECURITY_TEXT)
        .collect()
}

/// An address as the standard library writes it, or nothing.
fn address(text: Option<&str>) -> String {
    text.and_then(|text| text.parse::<std::net::IpAddr>().ok())
        .map(|ip| ip.to_string())
        .unwrap_or_default()
}

/// Suricata's time (`2026-11-20T10:00:00.123456+0000`), in seconds.
fn seconds(text: &str) -> Option<i64> {
    if text.len() > 64 {
        return None;
    }
    if let Ok(at) = text.parse::<jiff::Timestamp>() {
        return Some(at.as_second());
    }
    jiff::fmt::strtime::parse("%Y-%m-%dT%H:%M:%S%.f%z", text)
        .and_then(|parsed| parsed.to_timestamp())
        .ok()
        .map(|at| at.as_second())
}

/// Reads one line (already at most [`MAX_LINE`]). `now` is used for an
/// alert without a time Ghostship can read.
pub fn parse(line: &[u8], now: i64) -> Line {
    if line.len() > MAX_LINE {
        return Line::Refused;
    }
    // Cheap first: anything not kept is never parsed.
    match event_type(line) {
        Some(kind) if KEPT.contains(&kind) => {}
        Some(_) => return Line::Dropped,
        None => return Line::Refused,
    }
    if too_deep(line) {
        return Line::Refused;
    }
    let Ok(eve) = serde_json::from_slice::<Eve>(line) else {
        return Line::Refused;
    };
    let text = |text: Option<&String>| text.map(|t| plain(t)).unwrap_or_default();
    let port = |port: Option<u64>| port.and_then(|p| u16::try_from(p).ok());
    let event = |kind, signature_id, signature, category, severity: Option<u64>| {
        Line::Event(SecurityEvent {
            kind,
            at: eve.timestamp.as_deref().and_then(seconds).unwrap_or(now),
            signature_id,
            signature,
            category,
            severity: severity
                .and_then(|s| u8::try_from(s).ok())
                .unwrap_or_default(),
            proto: text(eve.proto.as_ref()),
            src_ip: address(eve.src_ip.as_deref()),
            src_port: port(eve.src_port),
            dest_ip: address(eve.dest_ip.as_deref()),
            dest_port: port(eve.dest_port),
            in_iface: text(eve.in_iface.as_ref()),
        })
    };
    match eve.event_type.as_str() {
        "alert" => {
            let Some(alert) = &eve.alert else {
                return Line::Refused;
            };
            event(
                SecurityKind::Alert,
                alert.signature_id.unwrap_or_default(),
                text(alert.signature.as_ref()),
                text(alert.category.as_ref()),
                alert.severity,
            )
        }
        "anomaly" => {
            let Some(anomaly) = &eve.anomaly else {
                return Line::Refused;
            };
            event(
                SecurityKind::Anomaly,
                0,
                text(anomaly.event.as_ref()),
                text(anomaly.kind.as_ref()),
                None,
            )
        }
        "stats" => {
            let Some(stats) = &eve.stats else {
                return Line::Refused;
            };
            let capture = stats.capture.as_ref();
            let engines = stats
                .detect
                .as_ref()
                .and_then(|detect| detect.engines.as_ref());
            let packets = capture
                .and_then(|c| c.kernel_packets)
                .or_else(|| stats.decoder.as_ref().and_then(|d| d.pkts))
                .unwrap_or_default();
            Line::Stats(Box::new(Stats {
                uptime: stats.uptime,
                packets,
                kernel_drops: capture.and_then(|c| c.kernel_drops).unwrap_or_default(),
                capture_drops: capture
                    .map(|c| {
                        c.kernel_ifdrops
                            .unwrap_or_default()
                            .saturating_add(c.errors.unwrap_or_default())
                    })
                    .unwrap_or_default(),
                rules_loaded: engines.and_then(|engines| {
                    engines
                        .iter()
                        .map(|engine| engine.rules_loaded)
                        .try_fold(0u64, |sum, n| n.map(|n| sum.saturating_add(n)))
                        .filter(|_| !engines.is_empty())
                }),
                rules_loaded_at: engines.and_then(|engines| {
                    engines
                        .iter()
                        .filter_map(|engine| engine.last_reload.as_deref().and_then(seconds))
                        .max()
                }),
            }))
        }
        // The sieve was fooled (an "event_type" inside some other text):
        // still not kept.
        _ => Line::Dropped,
    }
}

// ----------------------------------------------------------------- the reader

/// The same rule from the same address.
type GroupKey = (SecurityKind, u64, String, String);

struct Group {
    /// When the one sent was seen.
    since: i64,
    signature: String,
    severity: u8,
    /// Seen again since, not yet sent.
    repeats: u32,
}

/// The most repeat counts kept waiting to be sent (#219).
const MAX_REPEATS_KEPT: usize = 1_000;

/// What the reader keeps between looks: grouping, the rate limit, what
/// waits to be sent, and Suricata's health.
pub struct Reader {
    groups: HashMap<GroupKey, Group>,
    /// When each alert sent in the last minute was let through.
    sent: VecDeque<i64>,
    waiting: VecDeque<SecurityEvent>,
    repeats: VecDeque<SecurityRepeat>,
    more: u32,
    refused: u32,
    stats: Option<Stats>,
    /// When the last `stats` line was read (or the reader started).
    stats_seen: i64,
    stopped: bool,
    /// Stopped or started again since health was last sent.
    stopped_changed: bool,
    health_sent: Option<i64>,
    /// A new `stats` line since health was last sent.
    stats_new: bool,
    /// Bytes of the log skipped for falling behind, since reading started.
    skipped_bytes: u64,
}

impl Reader {
    pub fn new(now: i64) -> Self {
        Self {
            groups: HashMap::new(),
            sent: VecDeque::new(),
            waiting: VecDeque::new(),
            repeats: VecDeque::new(),
            more: 0,
            refused: 0,
            stats: None,
            stats_seen: now,
            stopped: false,
            stopped_changed: false,
            health_sent: None,
            stats_new: false,
            skipped_bytes: 0,
        }
    }

    /// How much of the log has been skipped so far; more than before is
    /// reported with the next health.
    pub fn skipped(&mut self, bytes: u64) {
        if bytes > self.skipped_bytes {
            self.skipped_bytes = bytes;
            self.stats_new = true;
        }
    }

    /// One line read from the log.
    pub fn line(&mut self, line: &[u8], now: i64) {
        match parse(line, now) {
            Line::Event(event) => self.event(event, now),
            Line::Stats(stats) => {
                self.stats = Some(*stats);
                self.stats_seen = now;
                self.stats_new = true;
            }
            Line::Dropped => {}
            Line::Refused => self.refused = self.refused.saturating_add(1),
        }
    }

    /// Lines skipped for being too long count as refused.
    pub fn too_long(&mut self, count: u32) {
        self.refused = self.refused.saturating_add(count);
    }

    /// An alert: a repeat within its hour is counted; a new one waits to be
    /// sent if it is within the rate limit, or is counted.
    pub fn event(&mut self, event: SecurityEvent, now: i64) {
        let key: GroupKey = (
            event.kind,
            event.signature_id,
            // A rule's id says which; an anomaly has only its name.
            if event.signature_id == 0 {
                event.signature.clone()
            } else {
                String::new()
            },
            event.src_ip.clone(),
        );
        if let Some(group) = self.groups.get_mut(&key)
            && now - group.since < GROUP_SECONDS
            && now >= group.since
        {
            group.repeats = group.repeats.saturating_add(1);
            return;
        }
        // An older one for the same key (its hour is up) is let go first.
        if let Some(old) = self.groups.remove(&key) {
            self.repeat_done(&key, &old);
        }
        self.sent.retain(|at| now - *at < 60 && *at <= now);
        if self.sent.len() >= SECURITY_EVENTS_A_MINUTE || self.waiting.len() >= MAX_WAITING {
            self.more = self.more.saturating_add(1);
            return;
        }
        self.sent.push_back(now);
        if self.groups.len() >= MAX_GROUPS {
            self.expire(now);
        }
        if self.groups.len() >= MAX_GROUPS
            && let Some(oldest) = self
                .groups
                .iter()
                .min_by_key(|(_, group)| group.since)
                .map(|(key, _)| key.clone())
            && let Some(old) = self.groups.remove(&oldest)
        {
            self.repeat_done(&oldest, &old);
        }
        self.groups.insert(
            key,
            Group {
                since: now,
                signature: event.signature.clone(),
                severity: event.severity,
                repeats: 0,
            },
        );
        self.waiting.push_back(event);
    }

    /// A group's hour is up: its count goes with the next report.
    fn repeat_done(&mut self, key: &GroupKey, group: &Group) {
        if group.repeats == 0 {
            return;
        }
        // Kept to a limit, like `waiting` (#219): past it, the count joins
        // "more".
        if self.repeats.len() >= MAX_REPEATS_KEPT {
            self.more = self.more.saturating_add(group.repeats);
            return;
        }
        let (kind, signature_id, _, src_ip) = key;
        self.repeats.push_back(SecurityRepeat {
            kind: *kind,
            signature_id: *signature_id,
            signature: group.signature.clone(),
            severity: group.severity,
            src_ip: src_ip.clone(),
            times: group.repeats,
        });
    }

    /// Groups whose hour is up are let go (their counts go with the next
    /// report).
    fn expire(&mut self, now: i64) {
        let done: Vec<GroupKey> = self
            .groups
            .iter()
            .filter(|(_, group)| now - group.since >= GROUP_SECONDS || now < group.since)
            .map(|(key, _)| key.clone())
            .collect();
        for key in done {
            if let Some(group) = self.groups.remove(&key) {
                self.repeat_done(&key, &group);
            }
        }
    }

    /// Looks at the time: hours that are up, and whether Suricata stopped.
    /// True if it stopped or started again just now.
    pub fn tick(&mut self, now: i64) -> bool {
        self.expire(now);
        let stopped = now - self.stats_seen >= SURICATA_STOPPED_SECONDS;
        if stopped != self.stopped {
            self.stopped = stopped;
            self.stopped_changed = true;
            return true;
        }
        false
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    fn health(&self, now: i64) -> SuricataHealth {
        let stats = self.stats.clone().unwrap_or_default();
        SuricataHealth {
            stopped: self.stopped,
            quiet_seconds: (now - self.stats_seen).max(0),
            uptime: stats.uptime,
            packets: stats.packets,
            kernel_drops: stats.kernel_drops,
            capture_drops: stats.capture_drops,
            rules_loaded: stats.rules_loaded,
            rules_age: stats.rules_loaded_at.map(|at| (now - at).max(0)),
            skipped_bytes: self.skipped_bytes,
        }
    }

    /// The report to send now, if there is anything: new alerts (as many
    /// as fit), counts of repeats, the "more" and "refused" counts, and
    /// health when it is due. What doesn't fit waits for the next one.
    pub fn report(&mut self, now: i64) -> Option<SecurityReport> {
        let mut report = SecurityReport::default();
        let mut used = 0;
        while report.events.len() < MAX_SECURITY_EVENTS {
            let Some(event) = self.waiting.front() else {
                break;
            };
            let bytes = size(event);
            if used + bytes > REPORT_BUDGET / 2 && !report.events.is_empty() {
                break;
            }
            used += bytes;
            report.events.extend(self.waiting.pop_front());
        }
        while report.repeats.len() < MAX_SECURITY_REPEATS {
            let Some(repeat) = self.repeats.front() else {
                break;
            };
            let bytes = size(repeat);
            if used + bytes > REPORT_BUDGET {
                break;
            }
            used += bytes;
            report.repeats.extend(self.repeats.pop_front());
        }
        report.more = std::mem::take(&mut self.more);
        report.refused = std::mem::take(&mut self.refused);
        let health_due = self.stopped_changed
            || (self.stats_new && self.health_sent.is_none_or(|at| now - at >= HEALTH_EVERY))
            || self
                .health_sent
                .is_none_or(|at| now - at >= 5 * HEALTH_EVERY);
        if health_due {
            report.health = Some(self.health(now));
            self.health_sent = Some(now);
            self.stats_new = false;
            self.stopped_changed = false;
        }
        (report != SecurityReport::default()).then_some(report)
    }

    /// Everything waiting, for the summary of time away: each rule's name,
    /// id, severity and how many times. The "more" count is kept as one
    /// line too.
    pub fn take_for_away(&mut self) -> Vec<crate::away::Intrusion> {
        let mut found: Vec<crate::away::Intrusion> = Vec::new();
        let mut add =
            |kind: SecurityKind, subject: String, signature_id: u64, severity: u8, times: u32| {
                if let Some(same) = found.iter_mut().find(|same| {
                    same.kind == kind
                        && same.signature_id == signature_id
                        && same.subject == subject
                }) {
                    same.times = same.times.saturating_add(times);
                    // The most serious one (1 is the most; 0 is none given).
                    if severity != 0 && (same.severity == 0 || severity < same.severity) {
                        same.severity = severity;
                    }
                } else {
                    found.push(crate::away::Intrusion {
                        kind,
                        subject,
                        signature_id,
                        severity,
                        times,
                    });
                }
            };
        for event in self.waiting.drain(..) {
            add(
                event.kind,
                event.signature,
                event.signature_id,
                event.severity,
                1,
            );
        }
        for repeat in self.repeats.drain(..) {
            add(
                repeat.kind,
                repeat.signature,
                repeat.signature_id,
                repeat.severity,
                repeat.times,
            );
        }
        let more = std::mem::take(&mut self.more);
        if more > 0 {
            add(SecurityKind::Alert, OVER_THE_LIMIT.to_string(), 0, 0, more);
        }
        found
    }
}

/// The away line for alerts past the rate limit.
pub const OVER_THE_LIMIT: &str = "More alerts (over 100 a minute)";

/// Serialized size, for fitting one message.
fn size<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX / 4, |bytes| bytes.len())
}

// ------------------------------------------------------------ the safety check

/// Checks where the log is before anything is read: its folder must be a
/// mount of its own, read-only (the kernel says so; a folder Ghostship just
/// can't write to isn't enough), with the file directly in it. `Err` says
/// why not, in words for the host's owner.
pub fn check_folder(eve: &Path) -> Result<(), String> {
    let Some(folder) = eve.parent().filter(|_| eve.file_name().is_some()) else {
        return Err(format!(
            "{} isn't a file's path. Give the full path of Suricata's eve.json, like /suricata/eve.json.",
            eve.display()
        ));
    };
    let shown = folder.display();
    let flags = rustix::fs::statvfs(folder)
        .map_err(|error| {
            format!("{shown} couldn't be looked at ({error}). Mount Suricata's log folder there, read-only (:ro).")
        })?
        .f_flag;
    if !flags.contains(rustix::fs::StatVfsMountFlags::RDONLY) {
        return Err(format!(
            "{shown} isn't mounted read-only. Mount Suricata's log folder there with :ro and start Ghostship again."
        ));
    }
    // Its own mount: a different device from the folder above it. (A
    // folder further inside the mount could be a link Suricata made.)
    let device = |path: &Path| std::fs::symlink_metadata(path).map(|meta| meta.dev());
    let above = folder.parent().unwrap_or(folder);
    match (device(folder), device(above)) {
        (Ok(here), Ok(up)) if here != up => Ok(()),
        _ => Err(format!(
            "{} must be directly in the top folder of its own read-only mount (like /suricata/eve.json with -v /srv/suricata/log:/suricata:ro).",
            eve.display()
        )),
    }
}

// --------------------------------------------------------------- the loop

/// Reads Suricata's log for as long as Ghostship runs, while it is
/// allowed: alerts go to Bottleship while it is reached, into the summary of
/// time away while it isn't.
pub async fn keep_reading(settings: crate::config::Settings) {
    let Some(eve) = settings.suricata_eve.clone() else {
        return;
    };
    loop {
        settings.wait_for("suricata").await;
        if !read_while_allowed(&settings, &eve).await {
            return;
        }
    }
}

/// Reads until it is turned off. False when it can't read at all.
async fn read_while_allowed(settings: &crate::config::Settings, eve: &Path) -> bool {
    let eve = eve.to_path_buf();
    let check = eve.clone();
    let checked = tokio::task::spawn_blocking(move || check_folder(&check))
        .await
        .unwrap_or_else(|_| Err("the check couldn't run".to_string()));
    if let Err(why) = checked {
        eprintln!("Suricata's alerts are not read: {why}");
        return false;
    }
    eprintln!("Reading Suricata's alerts from {}.", eve.display());
    let mut held = Some((Tail::new(&eve), Reader::new(crate::link::now())));
    let mut every = tokio::time::interval(Duration::from_secs(SECURITY_REPORT_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let Some((mut tail, mut reader)) = held.take() else {
            return false;
        };
        let now = crate::link::now();
        // Each line goes to the reader as it is found (nothing piles up).
        let read = tokio::task::spawn_blocking(move || {
            tail.read_lines(&mut |line| reader.line(line, now));
            reader.too_long(std::mem::take(&mut tail.too_long));
            reader.skipped(tail.skipped_bytes);
            (tail, reader)
        })
        .await;
        let Ok((tail, mut reader)) = read else {
            eprintln!("Suricata's log couldn't be read any more.");
            return false;
        };
        // Turned off, or not paired any more: nothing is kept.
        if !settings.allows_now("suricata") {
            return true;
        }
        if reader.tick(now) {
            if reader.stopped() {
                eprintln!("Suricata stopped: no health readings from it for 5 minutes.");
            } else {
                eprintln!("Suricata's health readings are back.");
            }
        }
        let stopped = reader.stopped();
        let reached = crate::away::reached(now);
        match reader.outgoing(reached, crate::away::security_wanted(), now) {
            Outgoing::Report(report) => {
                let sent = crate::away::send_now(FromGhostship::Security(report.clone())).await;
                if !sent {
                    // Waits for the next look: sent then, or kept for the
                    // summary of time away if Bottleship is away by then.
                    reader.put_back(report);
                }
            }
            Outgoing::Hold => {}
            Outgoing::Away(intrusions) => {
                crate::away::note_suricata(&settings.data, &intrusions, stopped, now);
            }
        }
        if reached {
            // "Stopped" in a summary still kept is marked over.
            crate::away::note_suricata(&settings.data, &[], stopped, now);
        }
        held = Some((tail, reader));
    }
}

/// What the reader has for Bottleship after a look.
#[derive(Debug, PartialEq)]
pub enum Outgoing {
    /// Send this now.
    Report(SecurityReport),
    /// For the summary of time away (Bottleship isn't reached).
    Away(Vec<crate::away::Intrusion>),
    /// Nothing to send, or a Bottleship that hasn't said it knows Suricata's
    /// messages (an older one would end the connection on them): alerts wait,
    /// within the usual limits, past which they are counted.
    Hold,
}

impl Reader {
    /// What to do with what was read: a report only for a Bottleship that
    /// said it knows them (`wanted`, step 50).
    pub fn outgoing(&mut self, reached: bool, wanted: bool, now: i64) -> Outgoing {
        if !reached {
            return Outgoing::Away(self.take_for_away());
        }
        if !wanted {
            return Outgoing::Hold;
        }
        self.report(now).map_or(Outgoing::Hold, Outgoing::Report)
    }

    /// A report that couldn't be sent: its alerts and counts wait again.
    fn put_back(&mut self, report: SecurityReport) {
        for event in report.events.into_iter().rev() {
            self.waiting.push_front(event);
        }
        for repeat in report.repeats.into_iter().rev() {
            self.repeats.push_front(repeat);
        }
        while self.repeats.len() > MAX_REPEATS_KEPT {
            if let Some(repeat) = self.repeats.pop_back() {
                self.more = self.more.saturating_add(repeat.times);
            }
        }
        self.more = self.more.saturating_add(report.more);
        self.refused = self.refused.saturating_add(report.refused);
        if report.health.is_some() {
            self.health_sent = None;
            self.stopped_changed = true;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use std::io::Write;

    fn alert(sid: u64, src: &str) -> String {
        format!(
            r#"{{"timestamp":"2026-11-20T10:00:00.123456+0000","flow_id":1,"in_iface":"eth0","event_type":"alert","src_ip":"{src}","src_port":51234,"dest_ip":"192.168.1.10","dest_port":443,"proto":"TCP","alert":{{"action":"allowed","gid":1,"signature_id":{sid},"rev":3,"signature":"ET SCAN test","category":"Attempted Information Leak","severity":2,"metadata":{{"x":["y"]}}}},"payload":"R0VUIC8=","packet":"AAAA","http":{{"hostname":"secret.example"}}}}"#
        )
    }

    fn event(sid: u64, src: &str) -> SecurityEvent {
        match parse(alert(sid, src).as_bytes(), 0) {
            Line::Event(event) => event,
            other => panic!("not an event: {other:?}"),
        }
    }

    #[test]
    fn an_alert_keeps_only_its_few_fields() {
        let event = event(2_100_498, "203.0.113.5");
        assert_eq!(
            event,
            SecurityEvent {
                kind: SecurityKind::Alert,
                at: 1_795_168_800,
                signature_id: 2_100_498,
                signature: "ET SCAN test".into(),
                category: "Attempted Information Leak".into(),
                severity: 2,
                proto: "TCP".into(),
                src_ip: "203.0.113.5".into(),
                src_port: Some(51234),
                dest_ip: "192.168.1.10".into(),
                dest_port: Some(443),
                in_iface: "eth0".into(),
            }
        );
        // Nothing of the payload, packet or web record went anywhere.
        let sent = serde_json::to_string(&event).unwrap();
        assert!(!sent.contains("R0VU") && !sent.contains("secret.example"));
    }

    #[test]
    fn only_alert_anomaly_and_stats_are_read() {
        for kind in [
            "dns", "http", "tls", "flow", "netflow", "fileinfo", "smtp", "ssh", "drop", "frame",
            "quic", "dhcp", "mqtt", "krb5",
        ] {
            let line = format!(r#"{{"event_type":"{kind}","dns":{{"rrname":"x"}}}}"#);
            assert_eq!(parse(line.as_bytes(), 0), Line::Dropped, "{kind}");
        }
        // Dropped unread: even broken JSON after a dropped kind isn't parsed.
        assert_eq!(parse(br#"{"event_type":"dns", broken"#, 0), Line::Dropped);
        let anomaly = br#"{"timestamp":"2026-11-20T10:00:00.000000+0000","event_type":"anomaly","src_ip":"192.168.104.9","dest_ip":"192.168.104.1","proto":"UDP","anomaly":{"type":"decode","event":"decoder.ipv4.trunc_pkt","layer":"proto_detect"},"packet":"AAAA"}"#;
        let Line::Event(event) = parse(anomaly, 0) else {
            panic!("an anomaly is kept")
        };
        assert_eq!(event.kind, SecurityKind::Anomaly);
        assert_eq!(event.signature, "decoder.ipv4.trunc_pkt");
        assert_eq!(event.category, "decode");
        assert!(matches!(
            parse(alert(1, "192.168.104.2").as_bytes(), 0),
            Line::Event(_)
        ));
        // A kind that fooled the sieve (inside another string) is still
        // dropped once parsed.
        let fooled = br#"{"x":"\"event_type\":\"alert\"","event_type":"dns"}"#;
        assert!(matches!(parse(fooled, 0), Line::Dropped | Line::Refused));
        // No event_type at all.
        assert_eq!(parse(br#"{"alert":{}}"#, 0), Line::Refused);
        // An alert line with no alert in it.
        assert_eq!(parse(br#"{"event_type":"alert"}"#, 0), Line::Refused);
    }

    #[test]
    fn hostile_lines_are_refused_or_plain() {
        // 1 MB: refused before parsing.
        let huge = format!(
            r#"{{"event_type":"alert","alert":{{"signature":"{}"}}}}"#,
            "a".repeat(1024 * 1024)
        );
        assert_eq!(parse(huge.as_bytes(), 0), Line::Refused);
        // Broken JSON.
        assert_eq!(
            parse(br#"{"event_type":"alert","alert":{"signature":"#, 0),
            Line::Refused
        );
        assert_eq!(parse(b"\xff\xfe\"event_type\":\"alert\"", 0), Line::Refused);
        // Deep nesting, under 16 KB.
        let deep = format!(
            r#"{{"event_type":"alert","alert":{{"signature_id":1}},"x":{}{}}}"#,
            "[".repeat(5000),
            "]".repeat(5000)
        );
        assert!(deep.len() < MAX_LINE);
        assert_eq!(parse(deep.as_bytes(), 0), Line::Refused);
        // Wrong types.
        assert_eq!(
            parse(
                br#"{"event_type":"alert","alert":{"signature_id":"one"}}"#,
                0
            ),
            Line::Refused
        );
        // HTML stays text; control and invisible characters go; long text
        // is cut; a bad address or port becomes nothing.
        let nasty = r#"{"event_type":"alert","src_ip":"<b>","src_port":70000,"in_iface":"eth0\u001b[31m","alert":{"signature_id":7,"signature":"<script>alert(1)</script>\u0000\u202e\u0007x","category":"LONG","severity":300}}"#
            .replace("LONG", &"c".repeat(1000));
        let Line::Event(event) = parse(nasty.as_bytes(), 0) else {
            panic!("kept")
        };
        assert_eq!(event.signature, "<script>alert(1)</script>x");
        assert_eq!(event.category.chars().count(), MAX_SECURITY_TEXT);
        assert_eq!(event.in_iface, "eth0[31m");
        assert_eq!(event.src_ip, "");
        assert_eq!(event.src_port, None);
        assert_eq!(event.severity, 0);
        assert_eq!(event.at, 0, "no time: Ghostship's");
    }

    #[test]
    fn stats_give_health_and_the_dropped_share() {
        let line = br#"{"timestamp":"2026-11-20T10:00:00.000000+0000","event_type":"stats","stats":{"uptime":3600,"capture":{"kernel_packets":10000,"kernel_drops":150,"kernel_ifdrops":40,"errors":10},"decoder":{"pkts":9800},"detect":{"engines":[{"id":0,"last_reload":"2026-11-19T10:00:00.000000+0000","rules_loaded":40000,"rules_failed":2}]}}}"#;
        let mut reader = Reader::new(1_795_168_800);
        reader.line(line, 1_795_168_800);
        let health = reader.report(1_795_168_800).unwrap().health.unwrap();
        assert_eq!(health.packets, 10_000);
        assert_eq!(health.kernel_drops, 150);
        assert_eq!(health.capture_drops, 50);
        assert_eq!(health.rules_loaded, Some(40_000));
        assert_eq!(health.rules_age, Some(24 * 60 * 60));
        assert_eq!(health.uptime, Some(3600));
        assert!(!health.stopped);
        assert!((health.dropped_percent() - 2.0).abs() < 1e-9);
        // No capture counters, no engines: the decoder's count, rules left out.
        let Line::Stats(stats) = parse(
            br#"{"event_type":"stats","stats":{"decoder":{"pkts":5}}}"#,
            0,
        ) else {
            panic!("stats")
        };
        assert_eq!(stats.packets, 5);
        assert_eq!(stats.rules_loaded, None);
        assert_eq!(stats.rules_loaded_at, None);
        assert_eq!(
            ghostship_proto::SuricataHealth::default().dropped_percent(),
            0.0
        );
    }

    #[test]
    fn stopped_when_stats_stop_for_five_minutes() {
        let stats = br#"{"event_type":"stats","stats":{"decoder":{"pkts":5}}}"#;
        let mut reader = Reader::new(0);
        reader.line(stats, 0);
        assert!(!reader.tick(299));
        assert!(reader.tick(300), "stopped");
        assert!(reader.stopped());
        let report = reader.report(300).unwrap();
        assert!(report.health.unwrap().stopped);
        assert!(!reader.tick(400), "said once");
        reader.line(stats, 500);
        assert!(reader.tick(500), "back");
        assert!(!reader.report(500).unwrap().health.unwrap().stopped);
    }

    #[test]
    fn repeats_within_the_hour_are_counted_not_sent() {
        let mut reader = Reader::new(0);
        for at in 0..50 {
            reader.event(event(1, "203.0.113.5"), at);
        }
        reader.event(event(1, "203.0.113.6"), 10);
        reader.event(event(2, "203.0.113.5"), 10);
        let report = reader.report(60).unwrap();
        assert_eq!(report.events.len(), 3, "one per rule and address");
        assert!(report.repeats.is_empty(), "counted until the hour is up");
        assert!(reader.report(61).is_none(), "nothing new");
        // The hour is up: the count goes, once.
        reader.tick(3600);
        let report = reader.report(3600).unwrap();
        assert_eq!(report.events.len(), 0);
        assert_eq!(report.repeats.len(), 1);
        assert_eq!(report.repeats[0].times, 49);
        assert_eq!(report.repeats[0].signature_id, 1);
        assert_eq!(report.repeats[0].src_ip, "203.0.113.5");
        // After the hour, the same alert is new again.
        reader.event(event(1, "203.0.113.5"), 3700);
        assert_eq!(reader.report(3700).unwrap().events.len(), 1);
    }

    #[test]
    fn repeat_counts_are_kept_to_a_limit() {
        // A Bottleship that never asks, or a flood of different alerts:
        // the counts past the limit join "more" (#219).
        let mut reader = Reader::new(0);
        let group = Group {
            since: 0,
            signature: "x".into(),
            severity: 2,
            repeats: 3,
        };
        for n in 0..(MAX_REPEATS_KEPT as u64 + 10) {
            let key = (
                SecurityKind::Alert,
                n,
                String::new(),
                "203.0.113.5".to_string(),
            );
            reader.repeat_done(&key, &group);
        }
        assert_eq!(reader.repeats.len(), MAX_REPEATS_KEPT);
        assert_eq!(reader.more, 30);
        let report = reader.report(1).unwrap();
        assert!(!report.repeats.is_empty());
        let sent = report.repeats.len();
        // Put back whole, still within the limit.
        reader.put_back(report);
        assert_eq!(reader.repeats.len(), MAX_REPEATS_KEPT);
        assert!(sent <= MAX_REPEATS_KEPT);
    }

    #[test]
    fn at_most_a_hundred_a_minute_then_a_count() {
        let mut reader = Reader::new(0);
        for n in 0..250u64 {
            reader.event(event(n + 1, "203.0.113.5"), 5);
        }
        let mut events = 0;
        let mut more = 0;
        while let Some(report) = reader.report(10) {
            assert!(report.events.len() <= MAX_SECURITY_EVENTS);
            let size = serde_json::to_vec(&FromGhostship::Security(report.clone()))
                .unwrap()
                .len();
            assert!(size <= ghostship_proto::MAX_MESSAGE);
            events += report.events.len();
            more += report.more;
        }
        assert_eq!(events, SECURITY_EVENTS_A_MINUTE);
        assert_eq!(more, 150);
        // A minute later there is room again.
        reader.event(event(9999, "203.0.113.5"), 70);
        assert_eq!(reader.report(70).unwrap().events.len(), 1);
    }

    #[test]
    fn an_older_bottleship_gets_no_reports() {
        let mut reader = Reader::new(0);
        reader.event(event(1, "203.0.113.5"), 0);
        // Reached, but it never said it knows Suricata's messages.
        assert_eq!(reader.outgoing(true, false, 10), Outgoing::Hold);
        assert_eq!(reader.outgoing(true, false, 20), Outgoing::Hold);
        // A Bottleship that knows them gets what waited.
        let Outgoing::Report(report) = reader.outgoing(true, true, 30) else {
            panic!("a report")
        };
        assert_eq!(report.events.len(), 1);
        // Held alerts still count against the limits.
        let mut flood = Reader::new(0);
        for n in 0..(MAX_WAITING as u64 + 50) {
            flood.event(event(n + 1, "203.0.113.5"), i64::try_from(n).unwrap() * 60);
            assert_eq!(flood.outgoing(true, false, 0), Outgoing::Hold);
        }
        assert_eq!(flood.waiting.len(), MAX_WAITING);
        assert_eq!(flood.more, 50);
    }

    #[test]
    fn while_away_alerts_become_lines_by_rule() {
        let mut reader = Reader::new(0);
        reader.event(event(1, "203.0.113.5"), 0);
        reader.event(event(1, "203.0.113.6"), 0);
        reader.event(event(1, "203.0.113.6"), 1);
        reader.tick(4000);
        let found = reader.take_for_away();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].times, 3);
        assert_eq!(found[0].signature_id, 1);
        assert!(reader.report(4000).is_some_and(|r| r.events.is_empty()));
    }

    fn append(path: &Path, text: &str) {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// One look: the lines it found.
    fn look(tail: &mut Tail) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        tail.read_lines(&mut |line| found.push(line.to_vec()));
        found
    }

    #[test]
    fn the_tail_starts_at_the_end_and_follows_rotation_and_truncation() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("eve.json");
        append(&path, "old 1\nold 2\n");
        let mut tail = Tail::new(&path);
        assert!(look(&mut tail).is_empty(), "old lines aren't read again");
        append(&path, "new 1\nnew");
        assert_eq!(look(&mut tail), vec![b"new 1".to_vec()]);
        append(&path, " 2\n");
        assert_eq!(look(&mut tail), vec![b"new 2".to_vec()]);
        // Rotated: the old file's last lines, then the new file's from its start.
        append(&path, "last of old\n");
        std::fs::rename(&path, folder.path().join("eve.json.1")).unwrap();
        append(&path, "first of new\n");
        assert_eq!(
            look(&mut tail),
            vec![b"last of old".to_vec(), b"first of new".to_vec()]
        );
        // Truncated (copytruncate): from the start again.
        std::fs::write(&path, "").unwrap();
        assert!(look(&mut tail).is_empty());
        append(&path, "after\n");
        assert_eq!(look(&mut tail), vec![b"after".to_vec()]);
        // A long line is skipped and counted; the next one is read.
        append(&path, &"x".repeat(MAX_LINE + 10));
        append(&path, "\nfine\n");
        assert_eq!(look(&mut tail), vec![b"fine".to_vec()]);
        assert_eq!(tail.too_long, 1);
        // A link put at the path isn't followed.
        std::fs::remove_file(&path).unwrap();
        let secret = folder.path().join("secret");
        std::fs::write(&secret, "").unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        append(&secret, "secret\n");
        let mut fresh = Tail::new(&path);
        assert!(look(&mut fresh).is_empty());
        append(&secret, "more secret\n");
        assert!(look(&mut fresh).is_empty());
        // Nor a pipe (it could hang).
        std::fs::remove_file(&path).unwrap();
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &path,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        assert!(look(&mut Tail::new(&path)).is_empty());
    }

    #[test]
    fn a_rotation_after_more_than_one_look_loses_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("eve.json");
        append(&path, "");
        let mut tail = Tail::new(&path);
        assert!(look(&mut tail).is_empty());
        // 9 MiB (more than one look reads), a marker, then rotated.
        let line = format!("{}\n", "y".repeat(1023));
        append(&path, &line.repeat(9 * 1024));
        append(&path, "marker\n");
        std::fs::rename(&path, folder.path().join("eve.json.1")).unwrap();
        append(&path, "new\n");
        let mut found = look(&mut tail);
        assert!(!found.iter().any(|line| line == b"marker"), "not yet");
        found.extend(look(&mut tail));
        assert_eq!(found.len(), 9 * 1024 + 2);
        assert_eq!(found[9 * 1024], b"marker".to_vec());
        assert_eq!(found[9 * 1024 + 1], b"new".to_vec());
        assert_eq!(tail.skipped_bytes, 0);
    }

    #[test]
    fn far_behind_it_jumps_to_the_end_and_counts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("eve.json");
        append(&path, "");
        let mut tail = Tail::new(&path);
        assert!(look(&mut tail).is_empty());
        let line = format!("{}\n", "z".repeat(1023));
        let backlog = MAX_BEHIND + 1024;
        append(
            &path,
            &line.repeat(usize::try_from(backlog / 1024).unwrap()),
        );
        assert!(look(&mut tail).is_empty(), "skipped, not read");
        assert_eq!(tail.skipped_bytes, backlog);
        append(&path, "after\n");
        assert_eq!(look(&mut tail), vec![b"after".to_vec()]);
        // The reader reports it with its health.
        let mut reader = Reader::new(0);
        reader.report(0);
        reader.skipped(tail.skipped_bytes);
        let health = reader.report(70).unwrap().health.unwrap();
        assert_eq!(health.skipped_bytes, backlog);
    }

    #[test]
    fn a_file_that_appears_later_is_read_from_its_start() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("eve.json");
        let mut tail = Tail::new(&path);
        assert!(look(&mut tail).is_empty());
        append(&path, "one\n");
        assert_eq!(look(&mut tail), vec![b"one".to_vec()]);
    }

    #[test]
    fn only_a_read_only_mount_of_its_own_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let eve = folder.path().join("eve.json");
        let why = check_folder(&eve).unwrap_err();
        assert!(why.contains("read-only"), "{why}");
        // Nothing made there.
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        let why = check_folder(Path::new("/no/such/folder/eve.json")).unwrap_err();
        assert!(why.contains("couldn't be looked at"), "{why}");
        assert!(check_folder(Path::new("/")).is_err());
    }
}

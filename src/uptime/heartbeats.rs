//! Heartbeats (step 49e, `f138`): for jobs Bottleship can't watch itself.
//!
//! A backup on another machine, a timed task or a script asks its own secret
//! address, `/heartbeat/<secret>`, each time it runs (`curl -fsS -m 10
//! https://…/heartbeat/hb_…`). When none comes within `every_seconds` and
//! `grace_seconds` of the last one (or of being made), the heartbeat is late:
//! one `heartbeat_late` alert, until a ping clears it with `heartbeat_back`.
//!
//! The secret is shown once, when it is made; only its SHA-256 is kept, as for
//! program tokens. A ping answers `204 No Content`, never `200`, so the
//! address (with its secret) is never counted on the visits page. A secret
//! can do one thing: say the job ran.

use rusqlite::{Connection, OptionalExtension};
use sha2::Digest;

use crate::events::{self, EventKind};

/// How a heartbeat's secret starts, so one is easy to recognise (and to
/// find if it leaks into a file).
pub const PREFIX: &str = "hb_";
/// The address a job asks; `{secret}` is the secret.
pub const PATH: &str = "/heartbeat/{secret}";
/// The same address with `/start` or `/fail` after it (Status, 0.0.5).
pub const SIGNAL_PATH: &str = "/heartbeat/{secret}/{signal}";
/// Shortest and longest wait between runs: a minute to 31 days.
pub const EVERY_RANGE: std::ops::RangeInclusive<i64> = 60..=31 * 24 * 60 * 60;
/// The most extra time before a late job counts as late: a day.
pub const MOST_GRACE: i64 = 24 * 60 * 60;
/// The longest name.
pub const MOST_NAME_CHARS: usize = 100;
/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "heartbeat";
/// The most heartbeats one Bottleship keeps.
pub const MOST: i64 = 200;

/// One heartbeat, as the admin's list shows it (never its secret).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heartbeat {
    pub id: i64,
    pub name: String,
    pub every_seconds: i64,
    pub grace_seconds: i64,
    pub made_at: i64,
    pub last_ping_at: Option<i64>,
    pub late: bool,
    /// When the running job started; None when none runs.
    pub started_at: Option<i64>,
    /// Its last word was that it failed.
    pub failed: bool,
    /// Paused: no alert comes, pings are still logged.
    pub paused: bool,
    /// When it was last resumed; it is counted from then.
    pub resumed_at: Option<i64>,
    /// A cron schedule (five fields) it follows in `zone`, instead of `every_seconds`.
    pub schedule: Option<String>,
    pub zone: String,
    /// How long a run that was started may take before it counts as stuck.
    pub max_run_seconds: Option<i64>,
    /// A started run that didn't finish in time (alerted once).
    pub stuck: bool,
}

/// Why a heartbeat couldn't be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Name,
    Every,
    Grace,
    /// A schedule that isn't five cron fields, or never comes.
    Schedule,
    /// A time zone Bottleship doesn't know.
    Zone,
    /// A longest run that is out of range.
    MaxRun,
    /// A schedule with less than [`LEAST_SCHEDULE_GRACE`] of extra time.
    ScheduleGrace,
    NameTaken,
    TooMany,
    NoRandom,
    /// Editing one that is not there (removed a moment ago).
    Missing,
}

fn hash(secret: &str) -> Vec<u8> {
    sha2::Sha256::digest(secret.as_bytes()).to_vec()
}

/// Whether a name, a wait and an extra time are fit to keep.
/// The optional parts of a heartbeat's times.
#[derive(Debug, Clone, Copy, Default)]
pub struct Extra<'a> {
    /// A cron schedule and its zone, if it follows one: both parts must be
    /// understood and it must come again.
    pub schedule: Option<(&'a str, &'a str)>,
    /// How long a started run may take: [`MOST_RUN`] at most, 60 seconds at least.
    pub max_run: Option<i64>,
}

/// The least extra time a scheduled heartbeat is given. The deadline of one
/// with none is the very second the job starts, so a job a few seconds late
/// (or a clock a few seconds fast) would be called late, then back.
pub const LEAST_SCHEDULE_GRACE: i64 = 60;

/// A ping this close before a scheduled time counts as that run (a job whose
/// clock runs a little ahead).
pub const EARLY_PING: i64 = 60;

/// The longest a run may be allowed to take.
pub const MOST_RUN: i64 = 7 * 24 * 60 * 60;

fn check_fields(
    name: &str,
    every_seconds: i64,
    grace_seconds: i64,
    extra: Extra,
    now: i64,
) -> Result<(), Refused> {
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(Refused::Name);
    }
    if extra
        .max_run
        .is_some_and(|run| !(60..=MOST_RUN).contains(&run))
    {
        return Err(Refused::MaxRun);
    }
    if extra.schedule.is_some() && grace_seconds < LEAST_SCHEDULE_GRACE {
        return Err(Refused::ScheduleGrace);
    }
    match extra.schedule {
        None if !EVERY_RANGE.contains(&every_seconds) => return Err(Refused::Every),
        Some((_, zone)) if !super::schedule::zone_known(zone) => return Err(Refused::Zone),
        Some((pattern, zone)) if !super::schedule::usable(pattern, zone, now) => {
            return Err(Refused::Schedule);
        }
        _ => {}
    }
    if !(0..=MOST_GRACE).contains(&grace_seconds) {
        return Err(Refused::Grace);
    }
    Ok(())
}

/// Where a heartbeat's tags are kept (with the status checks' tags, which
/// are keyed by address): `heartbeat:` and its number.
pub fn address(id: i64) -> String {
    format!("heartbeat:{id}")
}

/// Makes a heartbeat and gives its secret, shown once.
pub fn make(
    db: &Connection,
    name: &str,
    every_seconds: i64,
    grace_seconds: i64,
    extra: Extra,
    now: i64,
) -> rusqlite::Result<Result<String, Refused>> {
    let name = name.trim();
    if let Err(refused) = check_fields(name, every_seconds, grace_seconds, extra, now) {
        return Ok(Err(refused));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM heartbeats", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM heartbeats WHERE name = ?1)",
        [name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::NameTaken));
    }
    let Ok(bytes) = crate::auth::random_bytes::<32>() else {
        return Ok(Err(Refused::NoRandom));
    };
    let secret = {
        use base64::Engine;
        [
            PREFIX,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        ]
        .concat()
    };
    db.execute(
        "INSERT INTO heartbeats (name, secret_hash, every_seconds, grace_seconds, made_at, schedule, zone, max_run_seconds)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            name,
            hash(&secret),
            every_seconds,
            grace_seconds,
            now,
            extra.schedule.map(|(pattern, _)| pattern.trim()),
            extra.schedule.map_or("", |(_, zone)| zone),
            extra.max_run,
        ),
    )?;
    Ok(Ok(secret))
}

/// Whether `secret` has the shape of a heartbeat's: checked before any
/// database work, so a flood of made-up addresses never takes a write lock
/// (audit 2026-11-30, #390).
pub fn looks_like_secret(secret: &str) -> bool {
    secret.starts_with(PREFIX) && secret.len() <= 100
}

/// Whether a heartbeat has this secret. Only reads, so the address of a
/// job that doesn't exist never takes the write connection (a flood of
/// made-up secrets of the right shape would otherwise queue behind real
/// writes). The handler asks this first and pings only on `true`.
pub fn exists(db: &Connection, secret: &str) -> rusqlite::Result<bool> {
    if !looks_like_secret(secret) {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM heartbeats WHERE secret_hash = ?1)",
        [hash(secret)],
        |row| row.get(0),
    )
}

/// What a ping says (Status, 0.0.5): the job ran, started, or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Ran,
    Started,
    Failed,
}

impl Signal {
    /// The last part of the ping address: none, `/start`, `/fail`, or the
    /// job's exit code, `/0` for ran and `/1` to `/255` for failed (the code
    /// is kept with the ping).
    pub fn from_path(word: &str) -> Option<(Self, Option<u8>)> {
        match word {
            "start" => Some((Signal::Started, None)),
            "fail" => Some((Signal::Failed, None)),
            _ if !word.is_empty()
                && word.len() <= 3
                && word.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                let code: u8 = word.parse().ok()?;
                Some((
                    if code == 0 {
                        Signal::Ran
                    } else {
                        Signal::Failed
                    },
                    Some(code),
                ))
            }
            _ => None,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Signal::Ran => "ok",
            Signal::Started => "start",
            Signal::Failed => "fail",
        }
    }

    fn parse(code: &str) -> Self {
        match code {
            "start" => Signal::Started,
            "fail" => Signal::Failed,
            _ => Signal::Ran,
        }
    }
}

/// How many pings of each heartbeat are kept.
pub const KEPT_PINGS: i64 = 100;

/// One ping in a heartbeat's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ping {
    pub at: i64,
    pub signal: Signal,
    /// How long the run took, from its start ping.
    pub ms: Option<i64>,
    pub method: String,
    pub source: String,
    /// The exit code the job gave, from a ping at `/<number>`.
    pub exit_code: Option<i64>,
    /// The run ID the job gave (`?rid=`), pairing a start with its finish.
    pub rid: Option<String>,
    /// A short plain text the job sent (the body of a POST); never markup.
    pub note: String,
}

/// The longest run ID kept.
pub const MOST_RID_CHARS: usize = 40;
/// The most of a ping's text kept (characters); the rest is dropped.
pub const MOST_NOTE_CHARS: usize = 1_000;
/// The most bytes of a ping's body that are read at all.
pub const MOST_NOTE_BYTES: usize = 4 * MOST_NOTE_CHARS;

/// What a ping carries besides its kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct Details<'a> {
    pub exit_code: Option<u8>,
    /// A run ID that [`valid_rid`] accepts.
    pub rid: Option<&'a str>,
    /// Already cleaned by [`clean_note`].
    pub note: &'a str,
}

/// A run ID: 1 to 40 letters, digits, `-` or `_`.
pub fn valid_rid(rid: &str) -> bool {
    !rid.is_empty()
        && rid.len() <= MOST_RID_CHARS
        && rid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// A ping's text as it is kept: text only (invalid bytes become a
/// replacement mark, control characters other than new lines and tabs go),
/// the first [`MOST_NOTE_CHARS`] characters, trimmed. It is shown only as
/// plain text, escaped, and is never written to a log.
pub fn clean_note(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MOST_NOTE_BYTES)]);
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(MOST_NOTE_CHARS)
        .collect();
    kept.trim().to_string()
}

/// How many days of a heartbeat's history are kept.
pub const KEPT_DAYS: i64 = 400;

/// What happened on one day, for the history.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Day {
    pub ran: i64,
    pub failed: i64,
    pub started: i64,
    pub late: i64,
    pub stuck: i64,
    /// Runs with a measured time, their total and the longest, in ms.
    pub timed: i64,
    pub run_ms: i64,
    pub longest_ms: i64,
}

impl Day {
    /// A day with a failed, late or stuck run in it.
    pub fn problem(&self) -> bool {
        self.failed > 0 || self.late > 0 || self.stuck > 0
    }
}

/// The site's calendar day (`2026-12-21`) of a moment, for the history.
fn day_of(db: &Connection, at: i64) -> rusqlite::Result<String> {
    let zone = super::maintenance::site_zone(db)?;
    Ok(jiff::Timestamp::from_second(at)
        .map(|stamp| {
            stamp
                .to_zoned_datetime(zone)
                .strftime("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_else(|_| "1970-01-01".to_string()))
}

/// Counts one thing on a heartbeat's day, and a measured run's time.
fn count(
    db: &Connection,
    id: i64,
    at: i64,
    column: &str,
    run_ms: Option<i64>,
) -> rusqlite::Result<()> {
    // `column` is one of ours, never from a request.
    debug_assert!(["ran", "failed", "started", "late", "stuck"].contains(&column));
    let day = day_of(db, at)?;
    let ms = run_ms.unwrap_or(0);
    let timed = i64::from(run_ms.is_some());
    db.execute(
        &format!(
            "INSERT INTO heartbeat_days (heartbeat, day, {column}, timed, run_ms, longest_ms)
             VALUES (?1, ?2, 1, ?3, ?4, ?4)
             ON CONFLICT (heartbeat, day) DO UPDATE SET
                 {column} = {column} + 1, timed = timed + ?3, run_ms = run_ms + ?4,
                 longest_ms = max(longest_ms, ?4)"
        ),
        (id, day, timed, ms),
    )?;
    Ok(())
}

/// A heartbeat's history by day, oldest first, for the days from `from` to
/// `to` (`2026-12-01`, `2026-12-31`).
pub fn days(
    db: &Connection,
    id: i64,
    from: &str,
    to: &str,
) -> rusqlite::Result<Vec<(String, Day)>> {
    db.prepare(
        "SELECT day, ran, failed, started, late, stuck, timed, run_ms, longest_ms
         FROM heartbeat_days WHERE heartbeat = ?1 AND day BETWEEN ?2 AND ?3 ORDER BY day",
    )?
    .query_map((id, from, to), |row| {
        Ok((
            row.get(0)?,
            Day {
                ran: row.get(1)?,
                failed: row.get(2)?,
                started: row.get(3)?,
                late: row.get(4)?,
                stuck: row.get(5)?,
                timed: row.get(6)?,
                run_ms: row.get(7)?,
                longest_ms: row.get(8)?,
            },
        ))
    })?
    .collect()
}

/// A job ran (the plain ping address).
pub fn ping(db: &Connection, secret: &str, now: i64) -> rusqlite::Result<bool> {
    signal(db, secret, now, Signal::Ran, "GET", "")
}

/// A ping: kept in the log, and the heartbeat's state follows it. `now` is
/// in seconds, so a run's time is whole seconds (kept as milliseconds).
pub fn signal(
    db: &Connection,
    secret: &str,
    now: i64,
    signal: Signal,
    method: &str,
    source: &str,
) -> rusqlite::Result<bool> {
    signal_with(db, secret, now, signal, method, source, &Details::default())
}

/// A ping with its details: an exit code, a run ID, a text.
pub fn signal_with(
    db: &Connection,
    secret: &str,
    now: i64,
    signal: Signal,
    method: &str,
    source: &str,
    details: &Details,
) -> rusqlite::Result<bool> {
    if !looks_like_secret(secret) {
        return Ok(false);
    }
    let found: Option<(i64, String, bool, bool, Option<i64>, bool)> = db
        .query_row(
            "SELECT id, name, late, failed, started_at, paused FROM heartbeats WHERE secret_hash = ?1",
            [hash(secret)],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get::<_, i64>(2)? == 1,
                    row.get::<_, i64>(3)? == 1,
                    row.get(4)?,
                    row.get::<_, i64>(5)? == 1,
                ))
            },
        )
        .optional()?;
    let Some((id, name, was_late, was_failed, started_at, paused)) = found else {
        return Ok(false);
    };
    let was_stuck: bool =
        db.query_row("SELECT stuck FROM heartbeats WHERE id = ?1", [id], |row| {
            Ok(row.get::<_, i64>(0)? == 1)
        })?;
    // With a run ID, a finish pairs with the start that had the same one (runs
    // can overlap); without, with the latest start.
    let paired_start: Option<i64> = match details.rid {
        Some(rid) if signal != Signal::Started => db
            .query_row(
                "SELECT at FROM heartbeat_pings
                 WHERE heartbeat = ?1 AND kind = 'start' AND rid = ?2
                 ORDER BY at DESC, id DESC LIMIT 1",
                (id, rid),
                |row| row.get(0),
            )
            .optional()?,
        Some(_) => None,
        None => started_at,
    };
    let ms = match signal {
        Signal::Started => None,
        Signal::Ran | Signal::Failed => paired_start.map(|start| (now - start).max(0) * 1000),
    };
    // A finish that ends some other run than the latest start leaves that
    // one running.
    let ends_latest = details.rid.is_none() || paired_start == started_at;
    match signal {
        Signal::Started => {
            db.execute(
                "UPDATE heartbeats SET started_at = ?2 WHERE id = ?1",
                (id, now),
            )?;
        }
        Signal::Ran | Signal::Failed => {
            let failed = signal == Signal::Failed;
            db.execute(
                "UPDATE heartbeats SET last_ping_at = ?2, late = 0,
                        stuck = CASE WHEN ?4 = 1 THEN 0 ELSE stuck END, failed = ?3,
                        started_at = CASE WHEN ?4 = 1 THEN NULL ELSE started_at END
                 WHERE id = ?1",
                (id, now, i64::from(failed), i64::from(ends_latest)),
            )?;
            // A paused heartbeat says nothing to anyone.
            if !paused {
                if failed && !was_failed {
                    events::record(db, EventKind::HeartbeatFailed, &name, now)?;
                } else if !failed && (was_late || was_failed || (was_stuck && ends_latest)) {
                    events::record(db, EventKind::HeartbeatBack, &name, now)?;
                }
            }
        }
    }
    let method = if method == "POST" { "POST" } else { "GET" };
    let source: String = source.chars().take(45).collect();
    db.execute(
        "INSERT INTO heartbeat_pings (heartbeat, at, kind, ms, method, source, exit_code, rid, note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (
            id,
            now,
            signal.code(),
            ms,
            method,
            source,
            details.exit_code,
            details.rid,
            details.note,
        ),
    )?;
    match signal {
        Signal::Started => count(db, id, now, "started", None)?,
        Signal::Ran => count(db, id, now, "ran", ms)?,
        Signal::Failed => count(db, id, now, "failed", ms)?,
    }
    db.execute(
        "DELETE FROM heartbeat_pings WHERE heartbeat = ?1 AND id NOT IN
           (SELECT id FROM heartbeat_pings WHERE heartbeat = ?1 ORDER BY at DESC, id DESC LIMIT ?2)",
        (id, KEPT_PINGS),
    )?;
    Ok(true)
}

/// A heartbeat's pings, newest first.
pub fn pings(db: &Connection, id: i64) -> rusqlite::Result<Vec<Ping>> {
    db.prepare(
        "SELECT at, kind, ms, method, source, exit_code, rid, note FROM heartbeat_pings
         WHERE heartbeat = ?1 ORDER BY at DESC, id DESC",
    )?
    .query_map([id], |row| {
        Ok(Ping {
            at: row.get(0)?,
            signal: Signal::parse(&row.get::<_, String>(1)?),
            ms: row.get(2)?,
            method: row.get(3)?,
            source: row.get(4)?,
            exit_code: row.get(5)?,
            rid: row.get(6)?,
            note: row.get(7)?,
        })
    })?
    .collect()
}

/// How often it runs, for the lists: its schedule and zone, or its wait.
pub fn cadence(beat: &Heartbeat) -> String {
    match &beat.schedule {
        Some(pattern) => format!("{pattern} ({})", beat.zone),
        None => super::duration_words(beat.every_seconds),
    }
}

/// A time zone's name, the usual one for a new schedule.
pub fn zone_name(zone: &jiff::tz::TimeZone) -> String {
    zone.iana_name().unwrap_or("UTC").to_string()
}

/// When the next run is expected: a period after the last ping (or after it
/// was made or resumed), or the next time its schedule comes after that.
pub fn expected(beat: &Heartbeat) -> i64 {
    let base = beat
        .last_ping_at
        .unwrap_or(beat.made_at)
        .max(beat.resumed_at.unwrap_or(0));
    match &beat.schedule {
        // A ping up to a minute before a time is that time's run.
        Some(pattern) => {
            let from = beat
                .last_ping_at
                .map_or(beat.made_at, |ping| ping + EARLY_PING)
                .max(beat.resumed_at.unwrap_or(0));
            super::schedule::next_after(pattern, &beat.zone, from)
                .unwrap_or(base + beat.every_seconds)
        }
        None => base + beat.every_seconds,
    }
}

/// The moment it counts as late: expected, and the extra time past it.
pub fn deadline(beat: &Heartbeat) -> i64 {
    expected(beat) + beat.grace_seconds
}

/// A run that started and is still unfinished past the time its heartbeat
/// allows.
fn overran(beat: &Heartbeat, now: i64) -> bool {
    match (beat.started_at, beat.max_run_seconds) {
        (Some(start), Some(most)) => start + most < now,
        _ => false,
    }
}

/// Marks every heartbeat whose time has gone as late, with one `heartbeat_late`
/// each. Run every minute with the uptime checks.
pub fn check(db: &Connection, now: i64) -> rusqlite::Result<()> {
    for beat in list(db)? {
        if beat.paused || beat.late || deadline(&beat) >= now {
            continue;
        }
        let changed = db.execute(
            "UPDATE heartbeats SET late = 1 WHERE id = ?1 AND late = 0",
            [beat.id],
        )?;
        if changed == 1 {
            count(db, beat.id, now, "late", None)?;
            events::record(db, EventKind::HeartbeatLate, &beat.name, now)?;
        }
    }
    for beat in list(db)? {
        if beat.paused || beat.stuck || !overran(&beat, now) {
            continue;
        }
        let changed = db.execute(
            "UPDATE heartbeats SET stuck = 1 WHERE id = ?1 AND stuck = 0",
            [beat.id],
        )?;
        if changed == 1 {
            count(db, beat.id, now, "stuck", None)?;
            events::record(db, EventKind::HeartbeatStuck, &beat.name, now)?;
        }
    }
    // The history is kept for a while, not for ever.
    db.execute(
        "DELETE FROM heartbeat_days WHERE day < ?1",
        [day_of(db, now - KEPT_DAYS * 86_400)?],
    )?;
    Ok(())
}

/// Every heartbeat, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<Heartbeat>> {
    db.prepare(
        "SELECT id, name, every_seconds, grace_seconds, made_at, last_ping_at, late,
                started_at, failed, paused, resumed_at, schedule, zone, max_run_seconds, stuck
         FROM heartbeats ORDER BY name",
    )?
    .query_map([], |row| {
        Ok(Heartbeat {
            id: row.get(0)?,
            name: row.get(1)?,
            every_seconds: row.get(2)?,
            grace_seconds: row.get(3)?,
            made_at: row.get(4)?,
            last_ping_at: row.get(5)?,
            late: row.get::<_, i64>(6)? == 1,
            started_at: row.get(7)?,
            failed: row.get::<_, i64>(8)? == 1,
            paused: row.get::<_, i64>(9)? == 1,
            resumed_at: row.get(10)?,
            schedule: row.get(11)?,
            zone: row.get(12)?,
            max_run_seconds: row.get(13)?,
            stuck: row.get::<_, i64>(14)? == 1,
        })
    })?
    .collect()
}

/// Removes one; its secret stops working. The name, if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    let name = db
        .query_row(
            "DELETE FROM heartbeats WHERE id = ?1 RETURNING name",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    if name.is_some() {
        super::groups::forget(db, &address(id))?;
    }
    Ok(name)
}

/// Changes a heartbeat's name, wait and extra time (its secret stays). The
/// name it had, so the log can say what changed. Its pings, state and tags
/// stay; a heartbeat that was late is judged again by its new times.
pub fn update(
    db: &Connection,
    id: i64,
    name: &str,
    every_seconds: i64,
    grace_seconds: i64,
    extra: Extra,
    now: i64,
) -> rusqlite::Result<Result<String, Refused>> {
    let name = name.trim();
    if let Err(refused) = check_fields(name, every_seconds, grace_seconds, extra, now) {
        return Ok(Err(refused));
    }
    let old: Option<String> = db
        .query_row("SELECT name FROM heartbeats WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(old) = old else {
        return Ok(Err(Refused::Missing));
    };
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM heartbeats WHERE name = ?1 AND id <> ?2)",
        (name, id),
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::NameTaken));
    }
    db.execute(
        "UPDATE heartbeats SET name = ?2, every_seconds = ?3, grace_seconds = ?4,
                schedule = ?5, zone = ?6, max_run_seconds = ?7 WHERE id = ?1",
        (
            id,
            name,
            every_seconds,
            grace_seconds,
            extra.schedule.map(|(pattern, _)| pattern.trim()),
            extra.schedule.map_or("", |(_, zone)| zone),
            extra.max_run,
        ),
    )?;
    // Judged again by the new times, as `check` does: one that is no longer
    // late is cleared, quietly (no "back": it was never missed by these times).
    if let Some(beat) = list(db)?.into_iter().find(|beat| beat.id == id)
        && beat.late
        && deadline(&beat) >= now
    {
        db.execute("UPDATE heartbeats SET late = 0 WHERE id = ?1", [id])?;
    }
    if let Some(beat) = list(db)?.into_iter().find(|beat| beat.id == id)
        && beat.stuck
        && !overran(&beat, now)
    {
        db.execute("UPDATE heartbeats SET stuck = 0 WHERE id = ?1", [id])?;
    }
    Ok(Ok(old))
}

/// Pauses or resumes one: while paused it is never late and tells no one.
/// Resuming one that was paused counts the next run from `now`; resuming one
/// that isn't paused changes nothing. The name, if it was there.
pub fn set_paused(
    db: &Connection,
    id: i64,
    paused: bool,
    now: i64,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "UPDATE heartbeats SET paused = ?2,
                late = CASE WHEN ?2 = 1 THEN 0 ELSE late END,
                stuck = CASE WHEN ?2 = 1 THEN 0 ELSE stuck END,
                resumed_at = CASE WHEN ?2 = 0 AND paused = 1 THEN ?3 ELSE resumed_at END
         WHERE id = ?1 RETURNING name",
        (id, i64::from(paused), now),
        |row| row.get(0),
    )
    .optional()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn outbox(db: &Connection) -> Vec<(String, String)> {
        db.prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_made_up_secret_is_answered_by_a_read_and_never_needs_a_write() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        // A connection that refuses every write: `exists` still answers.
        db.execute_batch("PRAGMA query_only = ON").unwrap();
        assert!(exists(&db, &secret).unwrap());
        let made_up = format!("{PREFIX}{}", "A".repeat(43));
        assert!(!exists(&db, &made_up).unwrap());
        assert!(!exists(&db, "nonsense").unwrap());
        // And the ping itself is a write, which the same connection refuses.
        assert!(ping(&db, &secret, 2_000).is_err());
    }

    #[test]
    fn a_job_that_stops_pinging_is_late_once_and_back_on_its_next_ping() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        assert!(secret.starts_with(PREFIX));
        // On time, then just inside its grace: nothing.
        check(&db, 1_000 + 3600 + 600).unwrap();
        assert!(outbox(&db).is_empty());
        // Past it: late, once.
        check(&db, 1_000 + 3600 + 601).unwrap();
        check(&db, 1_000 + 9000).unwrap();
        assert_eq!(
            outbox(&db),
            [("heartbeat_late".to_string(), "Nightly backup".to_string())]
        );
        assert!(list(&db).unwrap()[0].late);
        // The job runs again: back, and its clock starts over.
        assert!(ping(&db, &secret, 10_000).unwrap());
        assert_eq!(
            outbox(&db)[1],
            ("heartbeat_back".into(), "Nightly backup".into())
        );
        let beat = &list(&db).unwrap()[0];
        assert!(!beat.late);
        assert_eq!(beat.last_ping_at, Some(10_000));
        check(&db, 10_000 + 4200).unwrap();
        assert_eq!(outbox(&db).len(), 2);
        // A ping on time says nothing.
        assert!(ping(&db, &secret, 10_100).unwrap());
        assert_eq!(outbox(&db).len(), 2);
    }

    #[test]
    fn only_the_right_secret_counts_and_only_its_hash_is_kept() {
        let db = db();
        let secret = make(&db, "Offsite copy", 86_400, 0, Extra::default(), 0)
            .unwrap()
            .unwrap();
        for wrong in ["", "hb_", "hb_nope", "bst_x", &secret[..secret.len() - 1]] {
            assert!(!ping(&db, wrong, 5).unwrap(), "{wrong:?}");
        }
        let kept: Vec<u8> = db
            .query_row("SELECT secret_hash FROM heartbeats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, hash(&secret));
        assert!(
            !kept
                .windows(8)
                .any(|w| secret.as_bytes().windows(8).any(|s| s == w))
        );
        // Removed: its secret stops working.
        let id = list(&db).unwrap()[0].id;
        assert_eq!(remove(&db, id).unwrap().as_deref(), Some("Offsite copy"));
        assert!(!ping(&db, &secret, 6).unwrap());
    }

    #[test]
    fn odd_heartbeats_are_refused() {
        let db = db();
        assert_eq!(
            make(&db, " ", 3600, 0, Extra::default(), 0).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(
            make(&db, "a\nb", 3600, 0, Extra::default(), 0).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(
            make(&db, &"x".repeat(101), 3600, 0, Extra::default(), 0).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(
            make(&db, "Job", 59, 0, Extra::default(), 0).unwrap(),
            Err(Refused::Every)
        );
        assert_eq!(
            make(&db, "Job", 3600, -1, Extra::default(), 0).unwrap(),
            Err(Refused::Grace)
        );
        assert_eq!(
            make(&db, "Job", 3600, MOST_GRACE + 1, Extra::default(), 0).unwrap(),
            Err(Refused::Grace)
        );
        make(&db, "Job", 3600, 0, Extra::default(), 0)
            .unwrap()
            .unwrap();
        assert_eq!(
            make(&db, "Job", 3600, 0, Extra::default(), 0).unwrap(),
            Err(Refused::NameTaken)
        );
        let secrets: std::collections::HashSet<String> = (0..20)
            .map(|n| {
                make(&db, &format!("Job {n}"), 3600, 0, Extra::default(), 0)
                    .unwrap()
                    .unwrap()
            })
            .collect();
        assert_eq!(secrets.len(), 20, "every secret is new");
    }

    #[test]
    fn a_start_then_a_ping_measures_the_run_and_a_failure_is_told_once() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        assert!(signal(&db, &secret, 2_000, Signal::Started, "GET", "192.0.2.1").unwrap());
        assert_eq!(list(&db).unwrap()[0].started_at, Some(2_000));
        assert!(signal(&db, &secret, 2_090, Signal::Ran, "POST", "192.0.2.1").unwrap());
        let beat = &list(&db).unwrap()[0];
        assert_eq!(
            (beat.started_at, beat.last_ping_at, beat.failed),
            (None, Some(2_090), false)
        );
        let log = pings(&db, beat.id).unwrap();
        assert_eq!(log[0].signal, Signal::Ran);
        assert_eq!(log[0].ms, Some(90_000));
        assert_eq!(log[0].method, "POST");
        assert_eq!(log[1].signal, Signal::Started);
        // A failure is told once, and the next good run is told as back.
        signal(&db, &secret, 3_000, Signal::Failed, "GET", "").unwrap();
        signal(&db, &secret, 3_100, Signal::Failed, "GET", "").unwrap();
        assert!(list(&db).unwrap()[0].failed);
        signal(&db, &secret, 3_200, Signal::Ran, "GET", "").unwrap();
        let told: Vec<String> = outbox(&db).into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(told, ["heartbeat_failed", "heartbeat_back"]);
        // An unknown method is kept as GET.
        signal(&db, &secret, 3_300, Signal::Ran, "DELETE", "").unwrap();
        assert_eq!(pings(&db, beat.id).unwrap()[0].method, "GET");
    }

    #[test]
    fn only_the_newest_pings_are_kept_and_go_with_their_heartbeat() {
        let db = db();
        let secret = make(&db, "Often", 60, 0, Extra::default(), 0)
            .unwrap()
            .unwrap();
        for at in 0..(KEPT_PINGS + 5) {
            ping(&db, &secret, at).unwrap();
        }
        let id = list(&db).unwrap()[0].id;
        let log = pings(&db, id).unwrap();
        assert_eq!(log.len() as i64, KEPT_PINGS);
        assert_eq!(log[0].at, KEPT_PINGS + 4);
        db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        remove(&db, id).unwrap();
        let left: i64 = db
            .query_row("SELECT count(*) FROM heartbeat_pings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        // The migrations leave nothing pointing at nothing.
        let broken: i64 = db
            .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(broken, 0);
    }

    #[test]
    fn an_edit_keeps_the_secret_and_the_pings_and_refuses_a_taken_name() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        make(&db, "Other", 3600, 0, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        assert!(ping(&db, &secret, 1_500).unwrap());
        let id = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.name == "Nightly backup")
            .unwrap()
            .id;
        assert_eq!(
            update(
                &db,
                id,
                "Weekly backup",
                7 * 86_400,
                3_600,
                Extra::default(),
                1_600
            )
            .unwrap()
            .unwrap(),
            "Nightly backup"
        );
        assert_eq!(
            update(&db, id, "Other", 3600, 0, Extra::default(), 1_600).unwrap(),
            Err(Refused::NameTaken)
        );
        assert_eq!(
            update(&db, id, "", 3600, 0, Extra::default(), 1_600).unwrap(),
            Err(Refused::Name)
        );
        assert_eq!(
            update(&db, id, "x", 5, 0, Extra::default(), 1_600).unwrap(),
            Err(Refused::Every)
        );
        assert_eq!(
            update(&db, id, "x", 3600, MOST_GRACE + 1, Extra::default(), 1_600).unwrap(),
            Err(Refused::Grace)
        );
        assert_eq!(
            update(&db, 9_999, "x", 3600, 0, Extra::default(), 1_600).unwrap(),
            Err(Refused::Missing)
        );
        // The same name on itself is fine; the old secret still works.
        assert!(
            update(&db, id, "Weekly backup", 86_400, 0, Extra::default(), 1_600)
                .unwrap()
                .is_ok()
        );
        assert!(exists(&db, &secret).unwrap());
        assert_eq!(pings(&db, id).unwrap().len(), 1);
        let beat = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.id == id)
            .unwrap();
        assert_eq!((beat.every_seconds, beat.grace_seconds), (86_400, 0));
    }

    #[test]
    fn a_paused_heartbeat_is_never_late_and_is_counted_from_its_resume() {
        let db = db();
        let secret = make(&db, "Nightly backup", 3600, 0, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        assert_eq!(
            set_paused(&db, id, true, 2_000).unwrap().as_deref(),
            Some("Nightly backup")
        );
        // Long past its time: paused, so nothing.
        check(&db, 1_000_000).unwrap();
        assert!(outbox(&db).is_empty());
        assert!(!list(&db).unwrap()[0].late);
        // A failing ping while paused is logged and tells no one.
        assert!(signal(&db, &secret, 1_000_100, Signal::Failed, "GET", "").unwrap());
        assert!(outbox(&db).is_empty());
        assert_eq!(pings(&db, id).unwrap().len(), 1);
        // Resumed at 2 000 000: not late until a period after that.
        set_paused(&db, id, false, 2_000_000).unwrap();
        check(&db, 2_000_000 + 3_599).unwrap();
        assert!(outbox(&db).is_empty());
        check(&db, 2_000_000 + 3_601).unwrap();
        assert_eq!(outbox(&db).len(), 1);
        assert_eq!(set_paused(&db, 9_999, true, 1).unwrap(), None);
    }

    #[test]
    fn tags_are_kept_by_address_and_go_with_the_heartbeat() {
        let db = db();
        make(&db, "Nightly backup", 3600, 0, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        let tag = super::super::groups::add_tag(&db, "Backups", "teal")
            .unwrap()
            .unwrap();
        assert!(super::super::groups::assign_tags(&db, &address(id), &[tag]).unwrap());
        let own = super::super::groups::memberships(&db)
            .unwrap()
            .remove(&address(id))
            .unwrap();
        assert_eq!(own.tags, [tag]);
        assert!(!super::super::groups::assign_tags(&db, &address(id), &[tag + 99]).unwrap());
        assert_eq!(
            super::super::groups::memberships(&db)
                .unwrap()
                .get(&address(id))
                .unwrap()
                .tags,
            [tag]
        );
        remove(&db, id).unwrap();
        assert!(
            !super::super::groups::memberships(&db)
                .unwrap()
                .contains_key(&address(id))
        );
    }

    #[test]
    fn an_edit_judges_a_late_heartbeat_again_by_its_new_times() {
        let db = db();
        make(&db, "Nightly backup", 86_400, 0, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        let late_at = 1_000 + 86_400 + 1;
        check(&db, late_at).unwrap();
        assert!(list(&db).unwrap()[0].late);
        assert_eq!(outbox(&db).len(), 1);
        // Still late by a shorter wait: stays late.
        update(
            &db,
            id,
            "Nightly backup",
            3_600,
            0,
            Extra::default(),
            late_at,
        )
        .unwrap()
        .unwrap();
        assert!(list(&db).unwrap()[0].late);
        // Weekly: not late now; cleared, and nothing more is said.
        update(
            &db,
            id,
            "Nightly backup",
            7 * 86_400,
            0,
            Extra::default(),
            late_at,
        )
        .unwrap()
        .unwrap();
        assert!(!list(&db).unwrap()[0].late);
        assert_eq!(outbox(&db).len(), 1);
        // And it can be late again by its new times, once.
        check(&db, 1_000 + 7 * 86_400 + 1).unwrap();
        assert_eq!(outbox(&db).len(), 2);
    }

    #[test]
    fn resuming_one_that_is_not_paused_changes_nothing() {
        let db = db();
        make(&db, "Nightly backup", 3600, 0, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        check(&db, 1_000 + 3_601).unwrap();
        assert!(list(&db).unwrap()[0].late);
        set_paused(&db, id, false, 9_000).unwrap();
        set_paused(&db, id, false, 9_500).unwrap();
        let beat = &list(&db).unwrap()[0];
        assert_eq!(beat.resumed_at, None);
        // Still late (and not alerted twice).
        assert!(beat.late);
        check(&db, 10_000).unwrap();
        assert_eq!(outbox(&db).len(), 1);
        // Paused then resumed twice: counted from the first resume only.
        set_paused(&db, id, true, 20_000).unwrap();
        set_paused(&db, id, false, 30_000).unwrap();
        set_paused(&db, id, false, 40_000).unwrap();
        assert_eq!(list(&db).unwrap()[0].resumed_at, Some(30_000));
    }

    /// Seconds since 1970 for a civil time in a zone.
    fn at(civil: &str, zone: &str) -> i64 {
        civil
            .parse::<jiff::civil::DateTime>()
            .unwrap()
            .in_tz(zone)
            .unwrap()
            .timestamp()
            .as_second()
    }

    #[test]
    fn a_schedule_is_late_only_after_its_time_in_its_zone_and_its_grace() {
        let db = db();
        let zone = "Europe/London";
        let made = at("2026-06-10T12:00:00", zone);
        let secret = make(
            &db,
            "Nightly",
            3600,
            600,
            Extra {
                schedule: Some(("30 2 * * *", zone)),
                ..Extra::default()
            },
            made,
        )
        .unwrap()
        .unwrap();
        let due = at("2026-06-11T02:30:00", zone);
        assert_eq!(expected(&list(&db).unwrap()[0]), due);
        // The wait is not used: an hour after it was made is not late.
        check(&db, made + 7_200).unwrap();
        check(&db, due + 600).unwrap();
        assert!(outbox(&db).is_empty());
        check(&db, due + 601).unwrap();
        check(&db, due + 9_000).unwrap();
        assert_eq!(outbox(&db).len(), 1);
        // It runs: back, and the next one is the next night's.
        assert!(ping(&db, &secret, due + 700).unwrap());
        assert_eq!(outbox(&db)[1].0, "heartbeat_back");
        assert_eq!(
            expected(&list(&db).unwrap()[0]),
            at("2026-06-12T02:30:00", zone)
        );
    }

    #[test]
    fn a_time_the_clocks_skip_is_expected_just_after_the_gap() {
        let db = db();
        let zone = "Europe/London";
        let made = at("2026-03-28T12:00:00", zone);
        make(
            &db,
            "Nightly",
            3600,
            60,
            Extra {
                schedule: Some(("30 1 * * *", zone)),
                ..Extra::default()
            },
            made,
        )
        .unwrap()
        .unwrap();
        // 01:30 on 29 March doesn't exist in London: expected at 02:00.
        let beat = list(&db).unwrap().remove(0);
        assert_eq!(expected(&beat), at("2026-03-29T02:00:00", zone));
        check(&db, expected(&beat) + 61).unwrap();
        assert_eq!(outbox(&db).len(), 1);
    }

    #[test]
    fn a_schedule_nobody_can_follow_is_refused_and_an_edit_can_switch_back() {
        let db = db();
        let now = at("2026-06-10T12:00:00", "UTC");
        for (pattern, zone, why) in [
            ("nonsense", "UTC", Refused::Schedule),
            ("0 2 30 2 *", "UTC", Refused::Schedule),
            ("0 0 2 * * *", "UTC", Refused::Schedule),
            ("0 2 * * *", "Mars/Olympus", Refused::Zone),
            ("0 2 * * *", "", Refused::Zone),
        ] {
            assert_eq!(
                make(
                    &db,
                    "Job",
                    3600,
                    60,
                    Extra {
                        schedule: Some((pattern, zone)),
                        ..Extra::default()
                    },
                    now
                )
                .unwrap(),
                Err(why),
                "{pattern} {zone}"
            );
        }
        assert!(list(&db).unwrap().is_empty());
        make(
            &db,
            "Job",
            3600,
            60,
            Extra {
                schedule: Some(("0 2 * * *", "UTC")),
                ..Extra::default()
            },
            now,
        )
        .unwrap()
        .unwrap();
        let id = list(&db).unwrap()[0].id;
        assert_eq!(list(&db).unwrap()[0].schedule.as_deref(), Some("0 2 * * *"));
        update(&db, id, "Job", 7_200, 0, Extra::default(), now)
            .unwrap()
            .unwrap();
        let beat = list(&db).unwrap().remove(0);
        assert_eq!((beat.schedule.as_deref(), beat.zone.as_str()), (None, ""));
        assert_eq!(expected(&beat), now + 7_200);
    }

    #[test]
    fn an_edit_to_a_schedule_judges_a_late_heartbeat_again() {
        let db = db();
        let made = at("2026-06-10T12:00:00", "UTC");
        make(&db, "Job", 3600, 0, Extra::default(), made)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        let now = made + 7_200;
        check(&db, now).unwrap();
        assert!(list(&db).unwrap()[0].late);
        // Nightly at 02:00: the next one is tomorrow, so it is not late now.
        update(
            &db,
            id,
            "Job",
            3600,
            60,
            Extra {
                schedule: Some(("0 2 * * *", "UTC")),
                ..Extra::default()
            },
            now,
        )
        .unwrap()
        .unwrap();
        assert!(!list(&db).unwrap()[0].late);
        assert_eq!(outbox(&db).len(), 1);
    }

    #[test]
    fn a_schedule_needs_a_minute_of_extra_time_and_a_few_seconds_either_way_do_not_matter() {
        // Apart: a job every hour would be late by the night this looks at.
        let other = db();
        let db = db();
        let zone = "UTC";
        let made = at("2026-06-10T12:00:00", zone);
        let nightly = Extra {
            schedule: Some(("30 2 * * *", zone)),
            ..Extra::default()
        };
        for grace in [0, 59] {
            assert_eq!(
                make(&db, "Job", 3600, grace, nightly, made).unwrap(),
                Err(Refused::ScheduleGrace)
            );
        }
        // A wait with no extra time is still fine.
        assert!(
            make(&other, "Plain", 3600, 0, Extra::default(), made)
                .unwrap()
                .is_ok()
        );
        let secret = make(&db, "Job", 3600, LEAST_SCHEDULE_GRACE, nightly, made)
            .unwrap()
            .unwrap();
        let id = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.name == "Job")
            .unwrap()
            .id;
        assert_eq!(
            update(&db, id, "Job", 3600, 0, nightly, made).unwrap(),
            Err(Refused::ScheduleGrace)
        );
        let due = at("2026-06-11T02:30:00", zone);
        // Five seconds late, with the least extra time: on time, no alert, even
        // when the check runs in between.
        check(&db, due + 5).unwrap();
        assert!(ping(&db, &secret, due + 5).unwrap());
        check(&db, due + 6).unwrap();
        assert!(outbox(&db).is_empty(), "{:?}", outbox(&db));
        let beat = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.id == id)
            .unwrap();
        assert_eq!(expected(&beat), at("2026-06-12T02:30:00", zone));
        // Two seconds early (a clock a little fast) is that night's run too, not
        // the next one expected two seconds later.
        let next = at("2026-06-12T02:30:00", zone);
        assert!(ping(&db, &secret, next - 2).unwrap());
        let beat = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.id == id)
            .unwrap();
        assert_eq!(expected(&beat), at("2026-06-13T02:30:00", zone));
        check(&db, next + 30).unwrap();
        assert!(outbox(&db).is_empty());
        // Far from early (an hour) is not that run.
        assert!(ping(&db, &secret, at("2026-06-13T01:30:00", zone)).unwrap());
        let beat = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.id == id)
            .unwrap();
        assert_eq!(expected(&beat), at("2026-06-13T02:30:00", zone));
    }

    #[test]
    fn a_run_that_started_and_never_finished_is_stuck_once_and_back_when_it_finishes() {
        let db = db();
        let watched = Extra {
            max_run: Some(600),
            ..Extra::default()
        };
        let secret = make(&db, "Backup", 86_400, 3_600, watched, 1_000)
            .unwrap()
            .unwrap();
        make(&db, "Unwatched", 86_400, 3_600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        assert!(signal(&db, &secret, 2_000, Signal::Started, "GET", "").unwrap());
        check(&db, 2_600).unwrap();
        assert!(outbox(&db).is_empty());
        check(&db, 2_601).unwrap();
        check(&db, 4_000).unwrap();
        assert_eq!(
            outbox(&db),
            [("heartbeat_stuck".to_string(), "Backup".to_string())]
        );
        let beat = list(&db)
            .unwrap()
            .into_iter()
            .find(|beat| beat.name == "Backup")
            .unwrap();
        assert!(beat.stuck && !beat.late);
        // It finishes at last: back, and nothing is stuck.
        assert!(ping(&db, &secret, 5_000).unwrap());
        assert_eq!(outbox(&db)[1].0, "heartbeat_back");
        assert!(!list(&db).unwrap().iter().any(|beat| beat.stuck));
        // A run that never said it started is never stuck.
        check(&db, 90_000).unwrap();
        assert_eq!(
            outbox(&db)
                .iter()
                .filter(|(kind, _)| kind == "heartbeat_stuck")
                .count(),
            1
        );
    }

    #[test]
    fn a_paused_or_edited_heartbeat_is_not_called_stuck() {
        let db = db();
        let secret = make(
            &db,
            "Backup",
            86_400,
            3_600,
            Extra {
                max_run: Some(600),
                ..Extra::default()
            },
            1_000,
        )
        .unwrap()
        .unwrap();
        let id = list(&db).unwrap()[0].id;
        signal(&db, &secret, 2_000, Signal::Started, "GET", "").unwrap();
        set_paused(&db, id, true, 2_100).unwrap();
        check(&db, 9_000).unwrap();
        assert!(outbox(&db).is_empty());
        set_paused(&db, id, false, 9_000).unwrap();
        check(&db, 9_001).unwrap();
        assert!(list(&db).unwrap()[0].stuck);
        // A longer allowance clears it quietly; a range error is refused.
        update(
            &db,
            id,
            "Backup",
            86_400,
            3_600,
            Extra {
                max_run: Some(86_400),
                ..Extra::default()
            },
            9_002,
        )
        .unwrap()
        .unwrap();
        assert!(!list(&db).unwrap()[0].stuck);
        assert_eq!(outbox(&db).len(), 1);
        assert_eq!(
            update(
                &db,
                id,
                "Backup",
                86_400,
                3_600,
                Extra {
                    max_run: Some(30),
                    ..Extra::default()
                },
                9_002
            )
            .unwrap(),
            Err(Refused::MaxRun)
        );
    }

    #[test]
    fn the_address_can_end_in_an_exit_code() {
        assert_eq!(Signal::from_path("0"), Some((Signal::Ran, Some(0))));
        assert_eq!(Signal::from_path("2"), Some((Signal::Failed, Some(2))));
        assert_eq!(Signal::from_path("255"), Some((Signal::Failed, Some(255))));
        assert_eq!(Signal::from_path("start"), Some((Signal::Started, None)));
        for not in ["256", "-1", "1e3", "1234", "", " 1", "+1", "０"] {
            assert_eq!(Signal::from_path(not), None, "{not}");
        }
    }

    #[test]
    fn run_ids_and_text_are_plain_and_bounded() {
        assert!(valid_rid("a1-B_2"));
        assert!(valid_rid(&"x".repeat(40)));
        for not in ["", &"x".repeat(41), "a b", "a/b", "a;b", "é", "a\nb"] {
            assert!(!valid_rid(not), "{not:?}");
        }
        assert_eq!(
            clean_note(b"  done\r\nline two\x00\x1b[31m  "),
            "done\nline two[31m"
        );
        assert_eq!(clean_note(&[0xff, b'a']), "\u{fffd}a");
        let long = "é".repeat(5_000);
        assert_eq!(clean_note(long.as_bytes()).chars().count(), MOST_NOTE_CHARS);
        // Markup stays text: it is escaped when shown, never interpreted.
        assert_eq!(clean_note(b"<script>x</script>"), "<script>x</script>");
    }

    #[test]
    fn a_finish_pairs_with_the_start_that_has_its_run_id_even_when_runs_overlap() {
        let db = db();
        let secret = make(&db, "Backup", 86_400, 3_600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        let with = |rid| Details {
            rid: Some(rid),
            ..Details::default()
        };
        signal_with(&db, &secret, 2_000, Signal::Started, "GET", "", &with("a")).unwrap();
        signal_with(&db, &secret, 2_100, Signal::Started, "GET", "", &with("b")).unwrap();
        // "a" finishes: measured from its own start, and "b" is still running.
        signal_with(&db, &secret, 2_300, Signal::Ran, "GET", "", &with("a")).unwrap();
        assert_eq!(list(&db).unwrap()[0].started_at, Some(2_100));
        let log = pings(&db, id).unwrap();
        assert_eq!(log[0].ms, Some(300_000));
        assert_eq!(log[0].rid.as_deref(), Some("a"));
        // "b" finishes: its own 250 s, and nothing is running.
        signal_with(&db, &secret, 2_350, Signal::Ran, "GET", "", &with("b")).unwrap();
        assert_eq!(pings(&db, id).unwrap()[0].ms, Some(250_000));
        assert_eq!(list(&db).unwrap()[0].started_at, None);
        // A finish with an ID nobody started has no time, and no start is touched.
        signal_with(&db, &secret, 3_000, Signal::Ran, "GET", "", &with("zzz")).unwrap();
        assert_eq!(pings(&db, id).unwrap()[0].ms, None);
    }

    #[test]
    fn an_exit_code_and_text_are_kept_with_the_ping() {
        let db = db();
        let secret = make(&db, "Backup", 86_400, 3_600, Extra::default(), 1_000)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        signal_with(
            &db,
            &secret,
            2_000,
            Signal::Failed,
            "POST",
            "192.0.2.1",
            &Details {
                exit_code: Some(2),
                rid: None,
                note: "disk full",
            },
        )
        .unwrap();
        let ping = &pings(&db, id).unwrap()[0];
        assert_eq!(
            (ping.signal, ping.exit_code, ping.note.as_str()),
            (Signal::Failed, Some(2), "disk full")
        );
        assert_eq!(outbox(&db)[0].0, "heartbeat_failed");
    }

    #[test]
    fn each_day_keeps_its_counts_and_times_and_old_days_go() {
        let db = db();
        let day1 = at("2026-12-01T10:00:00", "UTC");
        let secret = make(&db, "Backup", 3_600, 0, Extra::default(), day1)
            .unwrap()
            .unwrap();
        let id = list(&db).unwrap()[0].id;
        signal(&db, &secret, day1, Signal::Started, "GET", "").unwrap();
        signal(&db, &secret, day1 + 90, Signal::Ran, "GET", "").unwrap();
        signal(&db, &secret, day1 + 3_000, Signal::Failed, "GET", "").unwrap();
        // Late the next day (a check counts it once).
        check(&db, day1 + 86_400).unwrap();
        check(&db, day1 + 86_500).unwrap();
        let rows = days(&db, id, "2026-12-01", "2026-12-31").unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].0, "2026-12-01");
        let first = rows[0].1;
        assert_eq!(
            (first.started, first.ran, first.failed, first.late),
            (1, 1, 1, 0)
        );
        assert_eq!(
            (first.timed, first.run_ms, first.longest_ms),
            (1, 90_000, 90_000)
        );
        assert!(first.problem());
        assert_eq!(rows[1].0, "2026-12-02");
        assert_eq!(rows[1].1.late, 1);
        // The month asked for is the month returned.
        assert!(
            days(&db, id, "2027-01-01", "2027-01-31")
                .unwrap()
                .is_empty()
        );
        // A year and a bit later the first days are forgotten.
        check(&db, day1 + (KEPT_DAYS + 5) * 86_400).unwrap();
        assert!(
            days(&db, id, "2026-12-01", "2026-12-31")
                .unwrap()
                .is_empty()
        );
        // And they go with the heartbeat.
        db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        signal(
            &db,
            &secret,
            day1 + (KEPT_DAYS + 6) * 86_400,
            Signal::Ran,
            "GET",
            "",
        )
        .unwrap();
        remove(&db, id).unwrap();
        let left: i64 = db
            .query_row("SELECT count(*) FROM heartbeat_days", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_finish_of_an_older_run_does_not_clear_the_stuck_one() {
        let db = db();
        let secret = make(
            &db,
            "Backup",
            86_400,
            3_600,
            Extra {
                max_run: Some(600),
                ..Extra::default()
            },
            1_000,
        )
        .unwrap()
        .unwrap();
        let with = |rid| Details {
            rid: Some(rid),
            ..Details::default()
        };
        signal_with(&db, &secret, 2_000, Signal::Started, "GET", "", &with("a")).unwrap();
        signal_with(&db, &secret, 2_100, Signal::Started, "GET", "", &with("b")).unwrap();
        check(&db, 2_701).unwrap();
        assert!(list(&db).unwrap()[0].stuck);
        assert_eq!(outbox(&db).len(), 1);
        // "a" finishes: "b" is still the stuck run, so nothing is said or cleared.
        signal_with(&db, &secret, 2_800, Signal::Ran, "GET", "", &with("a")).unwrap();
        assert!(list(&db).unwrap()[0].stuck);
        check(&db, 2_900).unwrap();
        assert_eq!(outbox(&db).len(), 1, "{:?}", outbox(&db));
        // "b" finishes: back, once, and no longer stuck.
        signal_with(&db, &secret, 3_000, Signal::Ran, "GET", "", &with("b")).unwrap();
        assert!(!list(&db).unwrap()[0].stuck);
        assert_eq!(outbox(&db).len(), 2);
        assert_eq!(outbox(&db)[1].0, "heartbeat_back");
    }
}

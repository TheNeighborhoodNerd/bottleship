//! What Ghostship says matched: checked again, waited for, counted, and told as one
//! [`EventKind::ContainerAlert`] each.

use ghostship_proto::alerts::{EventMatch, LogMatch, MetricMatch, exit_words};
use rusqlite::{Connection, OptionalExtension, params};

use super::get;
use crate::events::{self, EventKind};

/// Alerts one rule tells in an hour; past it its matches are dropped (a later match comes if
/// the problem stays). Per rule, so a noisy rule never silences another; each place's own
/// hourly allowance still caps the total.
pub const PER_HOUR: i64 = 10;
/// The longest detail kept and sent.
const DETAIL_CHARS: usize = 300;

/// Whether one more alert of this rule fits this hour (counted when it does).
fn take_hour(db: &Connection, rule_id: i64, now: i64) -> rusqlite::Result<bool> {
    let found: Option<(i64, i64)> = db
        .query_row(
            "SELECT hour_start, told FROM container_alert_hour WHERE rule_id = ?1",
            [rule_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    // The clock stepping back keeps the count (the hour starts again from now).
    let (start, told) = match found {
        Some((start, told)) if now < start => (now, told),
        Some((start, told)) if now - start < 60 * 60 => (start, told),
        _ => (now, 0),
    };
    if told >= PER_HOUR {
        return Ok(false);
    }
    db.execute(
        "INSERT INTO container_alert_hour (rule_id, hour_start, told) VALUES (?1, ?2, ?3)
         ON CONFLICT (rule_id) DO UPDATE SET hour_start = excluded.hour_start, told = excluded.told",
        (rule_id, start, told + 1),
    )?;
    Ok(true)
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// One match: checked, waited for, counted, told. True if an alert was raised.
fn fire(
    db: &Connection,
    machine: &str,
    rule_id: u32,
    kind: &str,
    container: &str,
    detail: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let Some(saved) = get(db, i64::from(rule_id))? else {
        return Ok(false);
    };
    if !saved.enabled || saved.rule.kind() != kind || !saved.rule.on_machine(machine) {
        return Ok(false);
    }
    let container = cut(container.trim(), 120);
    let last: Option<i64> = db
        .query_row(
            "SELECT last_at FROM container_alert_hits WHERE rule_id = ?1 AND machine_id = ?2 AND container = ?3",
            params![saved.id, machine, container],
            |row| row.get(0),
        )
        .optional()?;
    if last.is_some_and(|at| now >= at && now - at < i64::from(saved.rule.cooldown_s())) {
        return Ok(false);
    }
    if !take_hour(db, saved.id, now)? {
        return Ok(false);
    }
    let detail = cut(detail, DETAIL_CHARS);
    db.execute(
        "INSERT INTO container_alert_hits (rule_id, machine_id, container, count, last_at, last_detail)
         VALUES (?1, ?2, ?3, 1, ?4, ?5)
         ON CONFLICT (rule_id, machine_id, container)
         DO UPDATE SET count = count + 1, last_at = excluded.last_at, last_detail = excluded.last_detail",
        params![saved.id, machine, container, now, detail],
    )?;
    let machine_name =
        crate::machines::get(db, machine)?.map_or_else(|| machine.to_owned(), |found| found.name);
    let subject = format!(
        "{}: {container} on {machine_name}: {detail}",
        cut(saved.rule.name(), 40)
    );
    events::record(db, EventKind::ContainerAlert, &subject, now)?;
    Ok(true)
}

/// What a log match says: its first line (the one with the level), redacted.
pub fn log_detail(found: &LogMatch) -> String {
    let first = found.lines.first().map(String::as_str).unwrap_or_default();
    let redacted = crate::machines::words::redact(first);
    let more = found.lines.len().saturating_sub(1);
    if more > 0 {
        format!("{redacted} (+{more} lines)")
    } else {
        redacted
    }
}

pub fn event_detail(found: &EventMatch) -> String {
    use ghostship_proto::alerts::EventName;
    let what = match found.event {
        EventName::Die => "stopped",
        EventName::Oom => "ran out of memory",
        EventName::Restart => "restarted",
        EventName::Stop => "was stopped",
        EventName::Start => "started",
        EventName::Unhealthy => "is unhealthy",
        EventName::Healthy => "is healthy again",
        EventName::Update => "was updated",
        EventName::UpdateAvailable => "has an update",
    };
    match found.exit_code {
        Some(code) => format!("{what} (exit code {})", exit_words(code)),
        None => what.to_owned(),
    }
}

pub fn metric_detail(found: &MetricMatch) -> String {
    format!("processor {:.0}%, memory {:.0}%", found.cpu, found.memory)
}

pub fn record_logs(
    db: &Connection,
    machine: &str,
    found: &[LogMatch],
    now: i64,
) -> rusqlite::Result<usize> {
    let mut told = 0;
    for m in found
        .iter()
        .take(ghostship_proto::alerts::MAX_MATCHES_PER_MESSAGE)
    {
        told += usize::from(fire(
            db,
            machine,
            m.rule,
            "log",
            &m.container,
            &log_detail(m),
            now,
        )?);
    }
    Ok(told)
}

pub fn record_events(
    db: &Connection,
    machine: &str,
    found: &[EventMatch],
    now: i64,
) -> rusqlite::Result<usize> {
    let mut told = 0;
    for m in found
        .iter()
        .take(ghostship_proto::alerts::MAX_MATCHES_PER_MESSAGE)
    {
        told += usize::from(fire(
            db,
            machine,
            m.rule,
            "event",
            &m.container,
            &event_detail(m),
            now,
        )?);
    }
    Ok(told)
}

pub fn record_metrics(
    db: &Connection,
    machine: &str,
    found: &[MetricMatch],
    now: i64,
) -> rusqlite::Result<usize> {
    let mut told = 0;
    for m in found
        .iter()
        .take(ghostship_proto::alerts::MAX_MATCHES_PER_MESSAGE)
    {
        told += usize::from(fire(
            db,
            machine,
            m.rule,
            "metric",
            &m.container,
            &metric_detail(m),
            now,
        )?);
    }
    Ok(told)
}

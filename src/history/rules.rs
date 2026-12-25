//! Alert rules on widgets' numbers (step 49c, f136): one kept number
//! above or below a value for some minutes raises one alert
//! ([`EventKind::NumberAlert`]); back within it for some minutes, one more
//! ([`EventKind::NumberCleared`]). Picked from menus, no query language.
//!
//! Each rule keeps its own state, checked in [`super::record`] in the same
//! savepoint as the reading that changed it, so an alert is raised exactly
//! when its reading is kept.

use rusqlite::{Connection, OptionalExtension};

use crate::events::{self, EventKind};

use super::{shown, words};

/// How long a number must be past the value before the alert (minutes).
pub const FOR_CHOICES: [i64; 6] = [1, 5, 10, 15, 30, 60];
/// How long it must be back before "back to normal" (minutes). At least
/// five, so a number flapping on and off sends at most about ten pairs an
/// hour per rule.
pub const CLEAR_CHOICES: [i64; 5] = [5, 10, 15, 30, 60];
/// The most rules on one number.
pub const MAX_PER_NUMBER: i64 = 4;
/// The most rules in all.
pub const MAX_RULES: i64 = 100;
/// Two readings further apart than this, and than twice the time between
/// the two before, start a run again: the app was down, or Bottleship
/// stopped. (Twice the usual time, so a number read once an hour or once
/// a day still has runs.)
pub const GAP: i64 = 60 * 60;
/// Number alerts told in an hour, in all rules together; past this they
/// are held back until the hour is over, so rules can't use up a place's
/// 30 an hour (`crate::alerts::PER_HOUR`) and hold back sign-in or backup
/// alerts.
pub const PER_HOUR: i64 = 10;
/// The longest a tile's title is in an alert, so the number and its value
/// always fit in the 200 characters of a subject.
const TITLE_CHARS: usize = 60;
/// The largest value a rule may have, either way: well past any count or
/// total, and shown in full by [`shown`].
pub const MAX_VALUE: f64 = 1e15;

/// Which side of the value is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Above,
    Below,
}

impl Direction {
    pub fn key(self) -> &'static str {
        match self {
            Self::Above => "above",
            Self::Below => "below",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "above" => Some(Self::Above),
            "below" => Some(Self::Below),
            _ => None,
        }
    }

    fn past(self, value: f64, limit: f64) -> bool {
        match self {
            Self::Above => value > limit,
            Self::Below => value < limit,
        }
    }
}

/// One rule, as the History page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: i64,
    pub series: i64,
    pub direction: Direction,
    pub value: f64,
    pub for_minutes: i64,
    pub clear_minutes: i64,
    pub made_by: Option<i64>,
    /// Its alert is on (started, not yet back to normal).
    pub firing: bool,
}

/// A rule as asked for on the form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewRule {
    pub series: i64,
    pub direction: Direction,
    pub value: f64,
    pub for_minutes: i64,
    pub clear_minutes: i64,
}

/// Why a rule wasn't made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The number is gone (or belongs to another tile).
    NoNumber,
    /// Not a finite number within [`MAX_VALUE`].
    BadValue,
    /// Minutes not from the menu.
    BadMinutes,
    /// [`MAX_PER_NUMBER`] rules on this number already.
    NumberFull,
    /// [`MAX_RULES`] rules in all already.
    Full,
}

/// Reads a value as typed: `50`, `2.5`, `-3`, `1,000`.
pub fn parse_value(typed: &str) -> Option<f64> {
    let cleaned: String = typed.trim().chars().filter(|c| *c != ',').collect();
    let value: f64 = cleaned.parse().ok()?;
    (value.is_finite() && value.abs() <= MAX_VALUE).then_some(value)
}

fn rule_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<Rule> {
    let direction: String = row.get(2)?;
    Ok(Rule {
        id: row.get(0)?,
        series: row.get(1)?,
        // The table's CHECK allows only these two.
        direction: Direction::from_key(&direction).unwrap_or(Direction::Above),
        value: row.get(3)?,
        for_minutes: row.get(4)?,
        clear_minutes: row.get(5)?,
        made_by: row.get(6)?,
        firing: row.get::<_, i64>(7)? == 1,
    })
}

const COLUMNS: &str =
    "id, series_id, direction, value, for_minutes, clear_minutes, made_by, firing";

/// A number's rules, oldest first.
pub fn rules(db: &Connection, series: i64) -> rusqlite::Result<Vec<Rule>> {
    db.prepare(&format!(
        "SELECT {COLUMNS} FROM number_rules WHERE series_id = ?1 ORDER BY id"
    ))?
    .query_map([series], rule_from)?
    .collect()
}

/// One rule, and the tile its number belongs to.
pub fn find(db: &Connection, id: i64) -> rusqlite::Result<Option<(Rule, i64)>> {
    db.query_row(
        "SELECT r.id, r.series_id, r.direction, r.value, r.for_minutes, r.clear_minutes,
                    r.made_by, r.firing, s.tile_id
               FROM number_rules r JOIN number_series s ON s.id = r.series_id
              WHERE r.id = ?1",
        [id],
        |row| Ok((rule_from(row)?, row.get(8)?)),
    )
    .optional()
}

/// How many rules there are in all.
pub fn count(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT COUNT(*) FROM number_rules", [], |row| row.get(0))
}

/// Makes a rule on one of `tile`'s numbers. It starts watching from the
/// next reading kept.
pub fn add(
    db: &Connection,
    tile: i64,
    rule: &NewRule,
    made_by: Option<i64>,
    now: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    let owner: Option<i64> = db
        .query_row(
            "SELECT tile_id FROM number_series WHERE id = ?1",
            [rule.series],
            |row| row.get(0),
        )
        .optional()?;
    if owner != Some(tile) {
        return Ok(Err(Refused::NoNumber));
    }
    if !rule.value.is_finite() || rule.value.abs() > MAX_VALUE {
        return Ok(Err(Refused::BadValue));
    }
    if !FOR_CHOICES.contains(&rule.for_minutes) || !CLEAR_CHOICES.contains(&rule.clear_minutes) {
        return Ok(Err(Refused::BadMinutes));
    }
    let on_number: i64 = db.query_row(
        "SELECT COUNT(*) FROM number_rules WHERE series_id = ?1",
        [rule.series],
        |row| row.get(0),
    )?;
    if on_number >= MAX_PER_NUMBER {
        return Ok(Err(Refused::NumberFull));
    }
    if count(db)? >= MAX_RULES {
        return Ok(Err(Refused::Full));
    }
    db.execute(
        "INSERT INTO number_rules (series_id, direction, value, for_minutes, clear_minutes,
                                   made_by, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (
            rule.series,
            rule.direction.key(),
            rule.value,
            rule.for_minutes,
            rule.clear_minutes,
            made_by,
            now,
        ),
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// Deletes a rule. An alert that is on sends no "back to normal".
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(db.execute("DELETE FROM number_rules WHERE id = ?1", [id])? == 1)
}

/// The Admin's username, if the Admin (the owner) made this rule.
pub fn made_by_admin(db: &Connection, rule: &Rule) -> rusqlite::Result<Option<String>> {
    let Some(account) = rule.made_by else {
        return Ok(None);
    };
    db.query_row(
        "SELECT username FROM accounts WHERE id = ?1 AND role = 'admin' AND owner = 1",
        [account],
        |row| row.get(0),
    )
    .optional()
}

/// What the Admin is told when a Co-Admin deletes their rule.
pub fn co_admin_words(co_admin: &str, admin: &str, about: &str, rule: &Rule) -> String {
    format!(
        "{co_admin} deleted a number alert rule {admin} made: {about} {}",
        described(rule)
    )
}

/// A rule in words: "above 50 for 5 minutes, back to normal after 10 minutes".
pub fn described(rule: &Rule) -> String {
    format!(
        "{} {} for {}, back to normal after {}",
        rule.direction.key(),
        shown(rule.value),
        minutes(rule.for_minutes),
        minutes(rule.clear_minutes)
    )
}

/// "1 minute", "5 minutes".
pub fn minutes(count: i64) -> String {
    if count == 1 {
        "1 minute".to_string()
    } else {
        format!("{count} minutes")
    }
}

/// What a rule's alerts are about: the tile and the number.
pub fn about(db: &Connection, series: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT t.title, s.read, s.name FROM number_series s JOIN tiles t ON t.id = s.tile_id
          WHERE s.id = ?1",
        [series],
        |row| {
            let (title, read, name): (String, i64, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            let long = title.chars().count() > TITLE_CHARS;
            let mut title: String = title.chars().take(TITLE_CHARS).collect();
            if long {
                title.push('…');
            }
            Ok([title.as_str(), ": ", &words::number_name(read, &name)].concat())
        },
    )
    .optional()
}

/// The start alert's subject.
pub fn started_words(about: &str, rule: &Rule, value: f64) -> String {
    fitted(about, &started_tail(rule, value))
}

fn started_tail(rule: &Rule, value: f64) -> String {
    format!(
        " is {}, {} {} for {}",
        shown(value),
        rule.direction.key(),
        shown(rule.value),
        minutes(rule.for_minutes)
    )
}

/// The "back to normal" alert's subject.
pub fn cleared_words(about: &str, rule: &Rule, value: f64) -> String {
    fitted(about, &cleared_tail(rule, value))
}

fn cleared_tail(rule: &Rule, value: f64) -> String {
    format!(
        " is back to {} (the rule: {} {})",
        shown(value),
        rule.direction.key(),
        shown(rule.value)
    )
}

/// A rule's state between readings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub over_since: Option<i64>,
    pub firing: bool,
    pub back_since: Option<i64>,
    pub last_at: Option<i64>,
    /// The time between the last reading and the one before.
    pub spacing: Option<i64>,
}

/// What a reading changes, before any alert: the runs moved on, and the
/// alert it would raise, if any. The state still says what it said before
/// that alert ([`raised`] makes the change once the alert can go out), so an
/// alert held back by the hourly limit is raised by a later reading.
pub fn advance(
    state: State,
    direction: Direction,
    limit: f64,
    (for_minutes, clear_minutes): (i64, i64),
    at: i64,
    value: f64,
) -> (State, Option<EventKind>) {
    let mut next = state;
    // A gap, or the clock stepping back: start the runs again from here.
    // An alert that is on stays on until the number is back.
    if let Some(last) = state.last_at {
        let apart = at - last;
        let usual = state
            .spacing
            .map_or(GAP, |spacing| spacing.saturating_mul(2));
        if apart <= 0 || (apart > GAP && apart > usual) {
            next.over_since = None;
            next.back_since = None;
        }
        next.spacing = (apart > 0).then_some(apart);
    }
    next.last_at = Some(at);
    let past = direction.past(value, limit);
    if !next.firing {
        if !past {
            next.over_since = None;
            return (next, None);
        }
        let since = next.over_since.unwrap_or(at);
        next.over_since = Some(since);
        let due = at - since >= for_minutes * 60;
        return (next, due.then_some(EventKind::NumberAlert));
    }
    if past {
        next.back_since = None;
        return (next, None);
    }
    let since = next.back_since.unwrap_or(at);
    next.back_since = Some(since);
    let due = at - since >= clear_minutes * 60;
    (next, due.then_some(EventKind::NumberCleared))
}

/// The state once `raised` went out: on after a start, off after a clear.
pub fn raised(state: State, raised: EventKind) -> State {
    State {
        firing: raised == EventKind::NumberAlert,
        over_since: None,
        back_since: None,
        ..state
    }
}

/// [`advance`], with the alert going out.
pub fn step(
    state: State,
    direction: Direction,
    limit: f64,
    minutes: (i64, i64),
    at: i64,
    value: f64,
) -> (State, Option<EventKind>) {
    let (next, raise) = advance(state, direction, limit, minutes, at, value);
    match raise {
        Some(kind) => (raised(next, kind), Some(kind)),
        None => (next, None),
    }
}

/// Checks a number's rules against a reading just kept, and raises their
/// alerts (in the caller's transaction). An alert the hourly limit holds
/// back is not lost: the rule stays as it was (not yet on, or still on),
/// so the next reading after the hour turns raises it, if the number is
/// still past its value (or still back).
pub fn check(db: &Connection, series: i64, at: i64, value: f64) -> rusqlite::Result<()> {
    let found: Vec<(Rule, State)> = db
        .prepare(&format!(
            "SELECT {COLUMNS}, over_since, back_since, last_at, spacing FROM number_rules
              WHERE series_id = ?1 ORDER BY id"
        ))?
        .query_map([series], |row| {
            let rule = rule_from(row)?;
            let state = State {
                over_since: row.get(8)?,
                firing: rule.firing,
                back_since: row.get(9)?,
                last_at: row.get(10)?,
                spacing: row.get(11)?,
            };
            Ok((rule, state))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if found.is_empty() {
        return Ok(());
    }
    let about = about(db, series)?.unwrap_or_default();
    for (rule, state) in found {
        let (mut next, raise) = advance(
            state,
            rule.direction,
            rule.value,
            (rule.for_minutes, rule.clear_minutes),
            at,
            value,
        );
        if let Some(kind) = raise
            && let Some(room) = take_hour(db, at)?
        {
            let tail = match kind {
                EventKind::NumberAlert => started_tail(&rule, value),
                _ => cleared_tail(&rule, value),
            };
            let note = if room == Room::Last { HELD_NOTE } else { "" };
            let said = fitted(&about, &[&tail, note].concat());
            events::record_about(db, kind, &said, &thing(rule.id), false, at)?;
            next = raised(next, kind);
        }
        db.execute(
            "UPDATE number_rules SET over_since = ?2, firing = ?3, back_since = ?4, last_at = ?5,
                                     spacing = ?6
              WHERE id = ?1",
            (
                rule.id,
                next.over_since,
                i64::from(next.firing),
                next.back_since,
                next.last_at,
                next.spacing,
            ),
        )?;
    }
    Ok(())
}

/// A rule whose number is about to go (its tile reads another app, address
/// or file version), kept to move it, or to say it is no longer watched.
#[derive(Debug, Clone)]
pub struct Leaving {
    read: i64,
    name: String,
    /// Same app and address: only the file's version changed.
    same_place: bool,
    about: String,
    rule: Rule,
    made_at: i64,
    state: State,
}

/// The rules on `tile`'s numbers that `source` (and `place`) will replace.
pub fn leaving(
    db: &Connection,
    tile: i64,
    source: &[u8],
    place: Option<&[u8]>,
) -> rusqlite::Result<Vec<Leaving>> {
    let found: Vec<(Leaving, i64)> = db
        .prepare(
            "SELECT r.id, r.series_id, r.direction, r.value, r.for_minutes, r.clear_minutes,
                    r.made_by, r.firing, r.made_at, r.over_since, r.back_since, r.last_at,
                    r.spacing, s.read, s.name, s.place IS NOT NULL AND s.place = ?3
               FROM number_rules r JOIN number_series s ON s.id = r.series_id
              WHERE s.tile_id = ?1 AND s.source <> ?2 ORDER BY r.id",
        )?
        .query_map((tile, source, place), |row| {
            let rule = rule_from(row)?;
            let state = State {
                over_since: row.get(9)?,
                firing: rule.firing,
                back_since: row.get(10)?,
                last_at: row.get(11)?,
                spacing: row.get(12)?,
            };
            Ok((
                Leaving {
                    made_at: row.get(8)?,
                    read: row.get(13)?,
                    name: row.get(14)?,
                    same_place: row.get::<_, Option<bool>>(15)?.unwrap_or(false),
                    about: String::new(),
                    rule,
                    state,
                },
                row.get(1)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut leaving = Vec::with_capacity(found.len());
    for (mut rule, series) in found {
        rule.about = about(db, series)?.unwrap_or_default();
        leaving.push(rule);
    }
    Ok(leaving)
}

/// After a tile's numbers were replaced: a rule whose number the new file
/// version still makes moves to it, as it was. Any other rule is gone, and
/// if its alert was on, one last alert says it is no longer watched.
pub fn arrive(
    db: &Connection,
    kept: &[super::Series],
    leaving: Vec<Leaving>,
    now: i64,
) -> rusqlite::Result<()> {
    for gone in leaving {
        let to = kept
            .iter()
            .find(|series| series.read == gone.read && series.name == gone.name)
            .filter(|_| gone.same_place);
        if let Some(to) = to {
            let rule = &gone.rule;
            db.execute(
                "INSERT INTO number_rules (series_id, direction, value, for_minutes, clear_minutes,
                                           made_by, made_at, over_since, firing, back_since,
                                           last_at, spacing)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                rusqlite::params![
                    to.id,
                    rule.direction.key(),
                    rule.value,
                    rule.for_minutes,
                    rule.clear_minutes,
                    rule.made_by,
                    gone.made_at,
                    gone.state.over_since,
                    i64::from(gone.state.firing),
                    gone.state.back_since,
                    gone.state.last_at,
                    gone.state.spacing,
                ],
            )?;
        } else if gone.rule.firing
            && let Some(room) = take_hour(db, now)?
        {
            let note = if room == Room::Last { HELD_NOTE } else { "" };
            let tail = [&unwatched_tail(&gone.rule), note].concat();
            events::record_about(
                db,
                EventKind::NumberCleared,
                &fitted(&gone.about, &tail),
                &thing(gone.rule.id),
                false,
                now,
            )?;
        }
    }
    Ok(())
}

/// What a rule's alerts are about, the same for its start and its end.
fn thing(rule: i64) -> String {
    [events::RULE, &rule.to_string()].concat()
}

fn unwatched_tail(rule: &Rule) -> String {
    format!(
        " is no longer watched: the widget changed what it reads (the rule: {} {})",
        rule.direction.key(),
        shown(rule.value)
    )
}

/// The longest subject an event keeps (`events::record` cuts the rest).
const SUBJECT_CHARS: usize = 200;

/// `about` and `tail` in one subject of at most [`SUBJECT_CHARS`]: `about`
/// (the tile and number's names) is cut first, so the value, the rule and
/// any note always fit.
pub fn fitted(about: &str, tail: &str) -> String {
    let room = SUBJECT_CHARS.saturating_sub(tail.chars().count());
    let about = if about.chars().count() > room {
        let mut cut: String = about.chars().take(room.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        about.to_string()
    };
    let mut whole = [about.as_str(), tail].concat();
    if whole.chars().count() > SUBJECT_CHARS {
        whole = whole.chars().take(SUBJECT_CHARS).collect();
    }
    whole
}

/// Added to the hour's last number alert.
pub const HELD_NOTE: &str = " (10 number alerts this hour: more wait for the next hour)";

/// Whether there is room for one more number alert this hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    Yes,
    /// The last one this hour.
    Last,
}

/// Counts one number alert against the hour, if there is room. The clock
/// stepping back keeps the count (the hour starts again from now), so it
/// can't hand out a fresh 10.
fn take_hour(db: &Connection, now: i64) -> rusqlite::Result<Option<Room>> {
    let found: Option<(i64, i64)> = db
        .query_row(
            "SELECT hour_start, told FROM number_alert_hour WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (start, told) = match found {
        Some((start, told)) if now < start => (now, told),
        Some((start, told)) if now - start < 60 * 60 => (start, told),
        _ => (now, 0),
    };
    if told >= PER_HOUR {
        if found.is_some_and(|(was, _)| was != start) {
            db.execute(
                "UPDATE number_alert_hour SET hour_start = ?1 WHERE id = 1",
                [start],
            )?;
        }
        return Ok(None);
    }
    db.execute(
        "INSERT INTO number_alert_hour (id, hour_start, told) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET hour_start = excluded.hour_start, told = excluded.told",
        (start, told + 1),
    )?;
    Ok(Some(if told + 1 == PER_HOUR {
        Room::Last
    } else {
        Room::Yes
    }))
}

/// The words of the rules part of a History page.
pub mod text {
    pub const HEADING: &str = "Alert rules";
    pub const INTRO: &str = "Get an alert when this number stays above or below a value, and another when it is back to normal. Alerts go to the places in Settings, Notifications that have number alerts ticked.";
    pub const NONE: &str = "No rules on this number yet.";
    pub const ON: &str = "(alert on now)";
    pub const DELETE: &str = "Delete rule";
    pub const ADD_HEADING: &str = "Add a rule";
    pub const DIRECTION: &str = "When the number is";
    pub const ABOVE: &str = "above";
    pub const BELOW: &str = "below";
    pub const VALUE: &str = "Value";
    pub const VALUE_HINT: &str = "A plain number, such as 50 or 2.5.";
    pub const FOR: &str = "For at least";
    pub const CLEAR: &str = "Back to normal after it has been back for";
    pub const ADD: &str = "Add rule";
    pub const NO_PLACE: &str = "No place gets number alerts yet, so a rule's alerts go nowhere. Tick them for a place in Settings, Alerts.";
    pub const NO_PLACE_LINK: &str = "Settings, Alerts";
    pub const PRIVATE: &str = "This tile isn't for everyone who signs in: a rule's alerts say the tile's name and this number to every place that gets number alerts, whoever reads it there.";
    pub const NUMBER_FULL: &str =
        "This number has 4 rules, the most it can have. Delete one to add another.";
    pub const FULL: &str = "Bottleship keeps at most 100 rules in all, and that limit is reached. Delete one to add another.";
    pub const BAD_VALUE: &str = "The value must be a plain number, such as 50 or 2.5.";
    pub const BAD_MINUTES: &str = "Pick the minutes from the lists.";
    pub const NO_NUMBER: &str = "That number is no longer kept, so no rule was added.";
    pub const ADDED: &str = "Rule added. It starts watching from the next reading.";
    pub const DELETED: &str = "Rule deleted.";
    /// What the activity log calls rules.
    pub const LOG_SUBJECT: &str = "number alert rules";

    /// Words read out after a heading or button: ": How many".
    pub fn of(what: &str) -> String {
        [": ", what].concat()
    }

    /// One rule in the list: "How many above 50 for 5 minutes, …".
    pub fn listed(number: &str, rule: &super::Rule) -> String {
        [number, " ", &super::described(rule)].concat()
    }

    pub fn added_log(about: &str, rule: &super::Rule) -> String {
        format!("added: {about} {}", super::described(rule))
    }

    pub fn deleted_log(about: &str, rule: &super::Rule) -> String {
        format!("deleted: {about} {}", super::described(rule))
    }
}

/// Every number series with its tile's title, as `Title: name`, sorted:
/// what the Status graphs offer.
pub fn series_named(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT s.id, t.title || ': ' || s.name FROM number_series s
         JOIN tiles t ON t.id = s.tile_id ORDER BY t.title, s.name",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// One number rule as the Status alerts list it: id, above (else below),
/// value, minutes, firing, its tile's id and `Title: name` of its series.
pub type NamedRule = (i64, bool, f64, i64, bool, i64, String);

/// Every number rule with its series' name, sorted by tile and series.
pub fn all_named(db: &Connection) -> rusqlite::Result<Vec<NamedRule>> {
    db.prepare(
        "SELECT r.id, r.direction = 'above', r.value, r.for_minutes, r.firing, t.id,
                t.title || ': ' || s.name
         FROM number_rules r JOIN number_series s ON s.id = r.series_id
         JOIN tiles t ON t.id = s.tile_id ORDER BY t.title, s.name, r.id",
    )?
    .query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get::<_, i64>(4)? == 1,
            row.get(5)?,
            row.get(6)?,
        ))
    })?
    .collect()
}

#[cfg(test)]
mod tests;

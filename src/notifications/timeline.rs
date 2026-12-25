//! Activity → Alerts as a timeline (2026-12-24): a person's alerts in the
//! order they came, those close together as one card. It goes by time only
//! and never says one thing caused another. A problem and its end are matched
//! by what they are about ([`crate::events::record_about`]); "still going" is
//! said only when the thing is still wrong now, and counts from its start.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::{KEEP, VISIBLE};
use crate::alerts::SUBJECT_LABEL;
use crate::events::{EventKind, Tone};

/// An alert this soon after the last one belongs with it.
const NEAR_SECONDS: i64 = 15 * 60;
/// A card covers no more than this, however many follow each other.
const LONGEST_SECONDS: i64 = 2 * 60 * 60;
/// An app not found among the checked ones for this long isn't checked any more.
const SEEN_SECONDS: i64 = 15 * 60;
/// The most characters of a name in a card's heading, and the most names.
const NAME_CHARS: usize = 40;
const MOST_NAMES: usize = 5;
/// The longest message shown without folding it.
const PLAIN_CHARS: usize = 240;

/// How a problem stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Course {
    /// Nothing known.
    Unknown,
    /// This many seconds, until the alert that said it was over.
    Lasted(i64),
    /// Over, but how long isn't known, or another alert says it.
    Over,
    /// Still so now, for this many seconds.
    Going(i64),
    /// This alert is the end of one that began this many seconds before.
    After(i64),
}

/// One alert on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub title: String,
    /// What it is about, as it was told; may be empty.
    pub subject: String,
    /// The message without its subject.
    pub message: String,
    pub at: i64,
    pub unread: bool,
    pub link: String,
    pub held: bool,
    pub tone: Tone,
    pub course: Course,
    kind: Option<EventKind>,
    thing: Option<String>,
    /// The alert this one is the end of.
    began: Option<i64>,
}

impl Entry {
    /// Whether it is about something wrong, which can be over.
    fn is_problem(&self) -> bool {
        self.tone == Tone::Problem || self.kind.is_some_and(EventKind::can_end)
    }

    fn is_over(&self) -> bool {
        matches!(self.course, Course::Lasted(_) | Course::Over)
    }

    /// Its message when that is all it says (no subject) and short enough
    /// to need no folding.
    pub fn plain(&self) -> Option<&str> {
        (self.subject.is_empty() && self.message.chars().count() <= PLAIN_CHARS)
            .then_some(self.message.as_str())
            .filter(|message| !message.is_empty())
    }

    /// What stands after its title in a list of several.
    pub fn short(&self) -> Option<&str> {
        self.plain()
            .or((!self.subject.is_empty()).then_some(self.subject.as_str()))
    }

    /// The app, host or job, without what is said about it.
    fn name(&self) -> String {
        name_of(self.kind, &self.subject)
    }
}

/// The app, host or job in an alert's subject, without what is said about it.
pub(super) fn name_of(kind: Option<EventKind>, subject: &str) -> String {
    let name = match kind {
        Some(EventKind::MachineWarning | EventKind::MachineCleared) => {
            subject.split(": ").next().unwrap_or(subject)
        }
        _ => subject,
    };
    short(name)
}

/// At most [`NAME_CHARS`] of a name, or of a message standing where a name
/// would. Cut once more, a cut one stays the same.
pub(crate) fn short(name: &str) -> String {
    if name.chars().count() > NAME_CHARS {
        let mut cut: String = name.chars().take(NAME_CHARS).collect();
        cut.push('…');
        cut
    } else {
        name.to_string()
    }
}

/// Alerts that came close together, oldest first; often only one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub entries: Vec<Entry>,
}

impl Group {
    pub fn at(&self) -> i64 {
        self.entries.first().map_or(0, |entry| entry.at)
    }

    pub fn unread(&self) -> bool {
        self.entries.iter().any(|entry| entry.unread)
    }

    /// Every id, as the read and delete forms take them.
    pub fn ids(&self) -> String {
        let ids: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.id.to_string())
            .collect();
        ids.join(",")
    }

    /// Whether something was wrong, all of it is over, and nothing else here
    /// needs a look.
    pub fn all_over(&self) -> bool {
        self.entries.iter().any(Entry::is_problem)
            && self
                .entries
                .iter()
                .all(|e| e.is_over() || (e.tone < Tone::Look && !e.is_problem()))
    }

    pub fn tone(&self) -> Tone {
        if self.all_over() {
            return Tone::Good;
        }
        self.entries
            .iter()
            .map(|entry| entry.tone)
            .max()
            .unwrap_or(Tone::Info)
    }

    /// A card's heading: what went wrong first and what followed, else what
    /// its alerts share.
    pub fn heading(&self) -> String {
        let mut names: Vec<(String, i64)> = Vec::new();
        for entry in self.entries.iter().filter(|entry| entry.is_problem()) {
            let name = entry.name();
            if !name.is_empty() && !names.iter().any(|(known, _)| *known == name) {
                names.push((name, entry.at));
            }
        }
        if let [(first, at), rest @ ..] = names.as_slice()
            && let Some((_, next)) = rest.first()
        {
            let more = rest.len().saturating_sub(MOST_NAMES - 1);
            let mut others: Vec<&str> = rest
                .iter()
                .take(MOST_NAMES - 1)
                .map(|(name, _)| name.as_str())
                .collect();
            let tail = words::more(more);
            if more > 0 {
                others.push(&tail);
            }
            return words::order(first, &others.join(", "), at < next);
        }
        if let [(name, _)] = names.as_slice() {
            // One thing went wrong; the rest may still be about it.
            let known = name.to_lowercase();
            let others = self
                .entries
                .iter()
                .filter(|entry| {
                    let said = [&entry.subject, "\n", &entry.message].concat();
                    !said.to_lowercase().contains(&known)
                })
                .count();
            // A cut name is found nowhere: then it stands alone.
            return if others == 0 || name.ends_with('…') {
                name.clone()
            } else {
                words::and_more(name, others)
            };
        }
        let same = |of: fn(&Entry) -> &str| {
            let first = self.entries.first().map(of).unwrap_or_default();
            (!first.is_empty() && self.entries.iter().all(|entry| of(entry) == first))
                .then(|| first.to_string())
        };
        same(|entry| &entry.subject)
            .or_else(|| same(|entry| &entry.title))
            .unwrap_or_else(|| words::TOGETHER.to_string())
    }

    /// "8 alerts in 16 min. All back to normal."
    pub fn summary(&self) -> String {
        let last = self.entries.last().map_or(0, |entry| entry.at);
        let mut said = words::count(self.entries.len(), last - self.at());
        if self.all_over() {
            said.push(' ');
            said.push_str(words::ALL_OVER);
        }
        said
    }
}

/// This admin's alerts as cards, oldest first; only the unread ones when
/// `unread_only`. A person keeps at most [`KEEP`], so all are read at once.
pub fn read(
    db: &Connection,
    account: i64,
    unread_only: bool,
    now: i64,
) -> rusqlite::Result<Vec<Group>> {
    let mut entries: Vec<Entry> = db
        .prepare(&format!(
            "SELECT id, kind, title, body, created_at, read_at IS NULL, link, held, thing
               FROM notifications WHERE {VISIBLE}
              ORDER BY created_at DESC, id DESC LIMIT ?3"
        ))?
        .query_map(params![account, true, KEEP], |row| {
            let key: String = row.get(1)?;
            let kind = EventKind::from_key(&key);
            let body: String = row.get(3)?;
            let (message, subject) = split(&body);
            Ok(Entry {
                id: row.get(0)?,
                title: row.get(2)?,
                tone: kind.map_or_else(|| plain_tone(&key), |kind| kind.tone(&subject)),
                subject,
                message,
                at: row.get(4)?,
                unread: row.get(5)?,
                link: row.get(6)?,
                held: row.get(7)?,
                course: Course::Unknown,
                kind,
                thing: row.get(8)?,
                began: None,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    for entry in &mut entries {
        let key = entry.kind.map_or("", EventKind::key);
        entry.link = super::opens(db, &entry.link, key, entry.thing.as_deref())?;
    }
    entries.reverse();
    match_ends(&mut entries);
    mark_going(db, &mut entries, now)?;
    if unread_only {
        entries.retain(|entry| entry.unread);
    }
    Ok(grouped(entries))
}

/// The mark of a notice that isn't an event: good to know, but one's own
/// account used from somewhere new is worth a look.
fn plain_tone(key: &str) -> Tone {
    if key == "own_sign_in" {
        Tone::Look
    } else {
        Tone::Info
    }
}

/// A stored body into its message and its subject. Bottleship's own words
/// come first and never hold the label.
pub(super) fn split(body: &str) -> (String, String) {
    let Some((message, rest)) = body.split_once(&["\n\n", SUBJECT_LABEL].concat()) else {
        return (body.to_string(), String::new());
    };
    match rest.split_once('\n') {
        Some((subject, note)) => ([message, "\n", note].concat(), subject.to_string()),
        None => (message.to_string(), rest.to_string()),
    }
}

/// Finds the end of each problem.
fn match_ends(entries: &mut [Entry]) {
    // By what they are about: the problems not yet over.
    let mut open: HashMap<String, Vec<usize>> = HashMap::new();
    for index in 0..entries.len() {
        let entry = &entries[index];
        let Some(kind) = entry.kind else { continue };
        let about = entry.thing.clone().unwrap_or_else(|| entry.subject.clone());
        if about.is_empty() {
            continue;
        }
        let at = entry.at;
        if kind.can_end() {
            open.entry(about).or_default().push(index);
            continue;
        }
        let Some(waiting) = open.get_mut(&about) else {
            continue;
        };
        let over: Vec<usize> = waiting
            .iter()
            .copied()
            .filter(|one| entries[*one].kind.is_some_and(|k| kind.ends().contains(&k)))
            .collect();
        waiting.retain(|one| !over.contains(one));
        // It began with the last alert of its kind: an earlier one may have
        // ended without a word.
        let Some(last) = over
            .iter()
            .rev()
            .find(|one| entries[**one].kind != Some(EventKind::AppStillDown))
        else {
            for one in over {
                entries[one].course = Course::Over;
            }
            continue;
        };
        let last = *last;
        let lasted = (at - entries[last].at).max(0);
        // A host's trouble is told again when it gets worse, so with several
        // alerts it isn't known which one it began with.
        let known = over.len() == 1 || !about.starts_with(crate::events::HOST);
        for one in over {
            entries[one].course = if one == last && known {
                Course::Lasted(lasted)
            } else {
                Course::Over
            };
        }
        if known {
            entries[index].course = Course::After(lasted);
        }
        entries[index].began = Some(entries[last].id);
    }
}

/// Marks the alerts about what is still wrong, with how long it has been. An
/// alert from before that is about an earlier time, whose end wasn't told or
/// was deleted.
fn mark_going(db: &Connection, entries: &mut [Entry], now: i64) -> rusqlite::Result<()> {
    let waits = |entry: &Entry| {
        entry.course == Course::Unknown && entry.kind.is_some_and(EventKind::can_end)
    };
    // The last alert about each thing.
    let mut last: HashMap<String, i64> = HashMap::new();
    for entry in entries.iter().filter(|entry| waits(entry)) {
        if let Some(thing) = &entry.thing {
            last.insert(thing.clone(), entry.at);
        }
    }
    for (thing, at) in last {
        let Some(since) = wrong_since(db, &thing, at, now)? else {
            continue;
        };
        for entry in entries.iter_mut().filter(|entry| {
            waits(entry) && entry.at >= since && entry.thing.as_deref() == Some(thing.as_str())
        }) {
            entry.course = Course::Going((now - since).max(0));
        }
    }
    Ok(())
}

/// Since when what an alert is about is wrong, if it still is; `last`, the
/// last alert about it, when it is wrong but the start isn't kept. `None`
/// when it is over or not known.
fn wrong_since(db: &Connection, thing: &str, last: i64, now: i64) -> rusqlite::Result<Option<i64>> {
    let since = |row: &rusqlite::Row<'_>| row.get(0);
    if let Some(address) = thing.strip_prefix(crate::events::APP) {
        // One no longer found is kept a while as it was last.
        db.query_row(
            "SELECT COALESCE(since, ?2) FROM monitors
              WHERE address = ?1 AND up = 0 AND skip = 0 AND seen_at >= ?3",
            params![address, last, now - SEEN_SECONDS],
            since,
        )
    } else if let Some(condition) = thing.strip_prefix(crate::events::HOST) {
        let mut parts = condition.splitn(3, '/');
        let (Some(host), Some(kind), Some(subject)) = (parts.next(), parts.next(), parts.next())
        else {
            return Ok(None);
        };
        db.query_row(
            "SELECT first_seen FROM machine_conditions
              WHERE machine_id = ?1 AND kind = ?2 AND subject = ?3",
            [host, kind, subject],
            since,
        )
    } else if let Some(rule) = thing.strip_prefix(crate::events::RULE) {
        db.query_row(
            "SELECT COALESCE(over_since, ?2) FROM number_rules
              WHERE CAST(id AS TEXT) = ?1 AND firing = 1",
            params![rule, last],
            since,
        )
    } else {
        return Ok(None);
    }
    .optional()
}

/// Alerts, oldest first, into cards.
fn grouped(entries: Vec<Entry>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    // When the newest card last got one by being near.
    let mut near = i64::MIN;
    for entry in entries {
        let fits = |group: &Group| entry.at - group.at() <= LONGEST_SECONDS;
        // An end goes with its problem, else next to what came just before.
        let own = entry.began.and_then(|began| {
            groups
                .iter()
                .rposition(|group| fits(group) && group.entries.iter().any(|one| one.id == began))
        });
        let last = groups.len().checked_sub(1);
        let index = own.or_else(|| {
            last.filter(|last| {
                entry.at.saturating_sub(near) <= NEAR_SECONDS && fits(&groups[*last])
            })
        });
        if index.is_none() || index == last {
            near = entry.at;
        }
        match index {
            Some(index) => groups[index].entries.push(entry),
            None => groups.push(Group {
                entries: vec![entry],
            }),
        }
    }
    groups
}

/// The timeline's own words.
pub mod words {
    use super::Course;
    use crate::events::Tone;

    pub const LEAD: &str =
        "Your alerts in the order they came. Those that came close together are one card.";
    pub const ORDER: &str = "Order";
    pub const NEWEST_FIRST: &str = "Newest first";
    pub const OLDEST_FIRST: &str = "Oldest first";
    pub const TODAY: &str = "Today";
    pub const YESTERDAY: &str = "Yesterday";
    pub const WHOLE_MESSAGE: &str = "Whole message";
    pub const WHOLE_MESSAGES: &str = "Whole messages";
    pub const TOGETHER: &str = "Close together";
    pub const ALL_OVER: &str = "All back to normal.";

    pub fn tone(tone: Tone) -> &'static str {
        match tone {
            Tone::Problem => "Problem",
            Tone::Look => "Look at this",
            Tone::Good => "Fixed or done",
            Tone::Info => "Good to know",
        }
    }

    /// "storage-box first, then Jellyfin, Immich"; only a list when the
    /// first two came in the same second.
    pub fn order(first: &str, others: &str, known: bool) -> String {
        if known {
            format!("{first} first, then {others}")
        } else {
            format!("{first}, {others}")
        }
    }

    pub fn more(count: usize) -> String {
        format!("{count} more")
    }

    /// "Vaultwarden, and 2 more"
    pub fn and_more(name: &str, count: usize) -> String {
        format!("{name}, and {}", more(count))
    }

    pub fn count(alerts: usize, seconds: i64) -> String {
        if seconds < 60 {
            format!("{alerts} alerts within a minute.")
        } else {
            format!("{alerts} alerts in {}.", length(seconds))
        }
    }

    pub fn delete_all(alerts: usize) -> String {
        format!("Delete all {alerts}")
    }

    /// How a problem stands, for its tag.
    pub fn course(course: Course) -> Option<String> {
        match course {
            Course::Unknown | Course::Over => None,
            Course::Lasted(seconds) => Some(format!("lasted {}", length(seconds))),
            Course::Going(seconds) => Some(format!("still going, {}", length(seconds))),
            Course::After(seconds) => Some(format!("after {}", length(seconds))),
        }
    }

    /// "under a minute", "14 min", "2 h 5 min", "3 days".
    pub fn length(seconds: i64) -> String {
        let minutes = seconds / 60;
        match (minutes / 60, minutes % 60) {
            (0, 0) => "under a minute".to_string(),
            (0, minutes) => format!("{minutes} min"),
            (hours, 0) if hours < 48 => format!("{hours} h"),
            (hours, minutes) if hours < 48 => format!("{hours} h {minutes} min"),
            (hours, _) => format!("{} days", hours / 24),
        }
    }
}

#[cfg(test)]
mod tests;

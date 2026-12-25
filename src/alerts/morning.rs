//! The one message sent when quiet hours end (2026-12-23): how many alerts
//! were held back and what is still wrong. Each place hears only of the
//! kinds it takes, and nothing is sent when nothing was held back for it.
//!
//! It goes by what [`super::quiet`] kept and not by the clock alone, so it is
//! also sent after a restart, or when quiet hours are switched off early.

use std::collections::BTreeMap;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

use super::{Alert, defanged, quiet, takers, words_for};
use crate::auth::GitSealer;
use crate::db::Db;
use crate::events::{Event, EventKind};

/// Older ones are no news any more (Bottleship was off for days).
const NEWS_SECONDS: i64 = 2 * 24 * 60 * 60;
/// After a message no place accepted.
const AGAIN: Duration = Duration::from_secs(15 * 60);
/// The most lines under each heading.
const MOST: usize = 8;

/// One place's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Morning {
    pub place: i64,
    pub alert: Alert,
    /// The apps it says are down: told, as an alert would.
    pub down: Vec<String>,
}

/// What is to be sent now, and the held alerts it is about, which count as
/// told from here on ([`put_back`] undoes that). Nothing during quiet hours.
pub fn take(db: &Connection, now: i64) -> rusqlite::Result<(Vec<i64>, Vec<Morning>)> {
    if quiet::running(db, now)?.is_some() {
        return Ok(Default::default());
    }
    let rows: Vec<(i64, String, String, Option<String>, i64)> = db
        .prepare(
            "SELECT id, kind, subject, address, at FROM held_alerts
              WHERE told = 0 AND at > ?1 ORDER BY id",
        )?
        .query_map([now - NEWS_SECONDS], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(Default::default());
    }
    let mut ids = Vec::with_capacity(rows.len());
    let mut by_place: BTreeMap<i64, Vec<Event>> = BTreeMap::new();
    for (id, kind, subject, address, at) in rows {
        ids.push(id);
        db.execute("UPDATE held_alerts SET told = 1 WHERE id = ?1", [id])?;
        let Some(kind) = EventKind::from_key(&kind) else {
            continue;
        };
        let event = Event {
            kind,
            subject,
            at,
            address,
            urgent: false,
        };
        for place in takers(db, &event)? {
            by_place.entry(place).or_default().push(event.clone());
        }
    }
    let mut mornings = Vec::new();
    for (place, events) in by_place {
        let (alert, down) = words_of(db, &events)?;
        mornings.push(Morning { place, alert, down });
    }
    Ok((ids, mornings))
}

/// Nobody got it: it is still to be told.
pub fn put_back(db: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for id in ids {
        db.execute("UPDATE held_alerts SET told = 0 WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn words_of(db: &Connection, events: &[Event]) -> rusqlite::Result<(Alert, Vec<String>)> {
    let mut wrong: Vec<String> = Vec::new();
    let mut down: Vec<String> = Vec::new();
    let mut other: Vec<String> = Vec::new();
    // Whether anything was held back that can be looked at again now.
    let mut looked = false;
    let add = |lines: &mut Vec<String>, line: String| {
        if !lines.contains(&line) {
            lines.push(line);
        }
    };
    for event in events {
        match event.kind {
            EventKind::AppDown | EventKind::AppStillDown => {
                looked = true;
                let address = event.address.as_deref().unwrap_or(&event.subject);
                let name: Option<String> = db
                    .query_row(
                        "SELECT name FROM monitors WHERE address = ?1 AND up = 0 AND skip = 0",
                        [address],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(name) = name {
                    add(&mut wrong, words::app_down(&defanged(&name)));
                    add(&mut down, address.to_owned());
                }
            }
            EventKind::BackupFailed => {
                looked = true;
                let failing: bool = db
                    .query_row(
                        "SELECT last_problem IS NOT NULL FROM backup_settings",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(false);
                if failing {
                    add(&mut wrong, words::BACKUP_FAILED.to_owned());
                }
            }
            EventKind::MachineWarning => looked = true,
            // Good news is in the count; what is still wrong says the rest.
            EventKind::AppUp | EventKind::MachineCleared | EventKind::BackupFinished => {}
            kind if kind.says_it_all() => add(&mut other, defanged(&event.subject)),
            kind => {
                let (title, _) = words_for(kind);
                add(
                    &mut other,
                    [title, ": ", &defanged(&event.subject)].concat(),
                );
            }
        }
    }
    let hosts: Vec<&Event> = events
        .iter()
        .filter(|event| event.kind == EventKind::MachineWarning)
        .collect();
    if let Some(first) = hosts.first() {
        // Begun since then, or told in these very words (one that got worse).
        for machine in crate::machines::list(db)? {
            for found in crate::machines::conditions::list(db, &machine.id)? {
                let said = crate::machines::words::condition_alert(
                    &machine.name,
                    &found.detail,
                    found.level,
                );
                // Written just before its alert was held.
                if found.first_seen >= first.at - 60
                    || hosts.iter().any(|event| event.subject == said)
                {
                    add(&mut wrong, defanged(&said));
                }
            }
        }
    }
    Ok((
        Alert {
            title: words::TITLE.to_owned(),
            message: words::message(events.len(), &wrong, &other, looked),
        },
        down,
    ))
}

/// Sends it once quiet hours are over, for as long as Bottleship runs.
pub async fn keep_telling(db: Db, sealer: GitSealer, mail: crate::mail::Mail) {
    let mut minutely = tokio::time::interval(Duration::from_secs(60));
    minutely.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minutely.tick().await;
        let now = crate::web::now();
        let sealer = sealer.clone();
        let found = db
            .call(move |db| {
                let step = db.transaction()?;
                let (ids, mornings) = take(&step, now)?;
                let mut ready = Vec::new();
                for morning in mornings {
                    if let Some(to) = super::opened(&step, &sealer, morning.place)? {
                        ready.push((morning, to));
                    }
                }
                step.commit()?;
                Ok((ids, ready))
            })
            .await;
        let (ids, ready) = match found {
            Ok(found) => found,
            Err(error) => {
                eprintln!("Bottleship couldn't look for alerts held back by quiet hours: {error}");
                continue;
            }
        };
        if ready.is_empty() {
            continue;
        }
        let mut any = false;
        for (morning, to) in ready {
            let problem = super::send(&to, &morning.alert, &mail, 3).await;
            let got = problem.is_none();
            any |= got;
            let at = crate::web::now();
            let _ = db
                .call(move |db| {
                    super::note(db, morning.place, problem.as_deref(), at)?;
                    if got {
                        for address in &morning.down {
                            super::monitors::set_told(db, address, false)?;
                        }
                    }
                    Ok(())
                })
                .await;
        }
        if !any {
            let _ = db.call(move |db| put_back(db, &ids)).await;
            tokio::time::sleep(AGAIN).await;
        }
    }
}

mod words {
    use super::MOST;

    pub const TITLE: &str = "Quiet hours are over";
    pub const BACKUP_FAILED: &str = "The last scheduled backup failed";

    pub fn app_down(name: &str) -> String {
        format!("{name} isn't answering")
    }

    fn listed(text: &mut String, heading: &str, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        text.push_str("\n\n");
        text.push_str(heading);
        for line in lines.iter().take(MOST) {
            text.push_str("\n- ");
            text.push_str(line);
        }
        if lines.len() > MOST {
            text.push_str(&format!("\n- and {} more", lines.len() - MOST));
        }
    }

    pub fn message(count: usize, wrong: &[String], other: &[String], looked: bool) -> String {
        let mut text = if count == 1 {
            "1 alert was held back.".to_owned()
        } else {
            format!("{count} alerts were held back.")
        };
        listed(&mut text, "Still wrong:", wrong);
        if wrong.is_empty() && looked {
            text.push_str(" The app, host and backup problems among them are over.");
        }
        listed(&mut text, "Also held back:", other);
        text.push_str("\n\nThe bell and Activity, Alerts have every one.");
        text
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::alerts::{Destination, add};

    const NIGHT: i64 = 26 * 60 * 60;
    const MORNING: i64 = 31 * 60 * 60;

    /// Quiet from 23:00 until 07:00, and an app that is down.
    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut db).unwrap();
        let on = quiet::Quiet {
            on: true,
            ..quiet::Quiet::default()
        };
        assert!(quiet::set(&db, &on).unwrap());
        db.execute(
            "INSERT INTO monitors (address, name, up, seen_at) VALUES ('http://a', 'Photos', 0, 1)",
            [],
        )
        .unwrap();
        db
    }

    fn place(db: &Connection, name: &str, kinds: &[EventKind]) -> i64 {
        let to = Destination::Email {
            to: format!("{name}@example.com"),
        };
        add(db, &to, kinds, 1).unwrap()
    }

    fn held(db: &Connection, kind: EventKind, subject: &str, address: Option<&str>) {
        let event = Event {
            kind,
            subject: subject.to_owned(),
            at: NIGHT,
            address: address.map(str::to_owned),
            urgent: false,
        };
        quiet::hold(db, &event, NIGHT).unwrap();
    }

    #[test]
    fn each_place_hears_once_of_what_it_takes_and_only_afterwards() {
        let db = db();
        let apps = place(&db, "apps", &[EventKind::AppDown, EventKind::AppUp]);
        let rest = place(&db, "rest", &[EventKind::BackupFailed]);
        place(&db, "none", &[EventKind::DeviceNew]);
        held(&db, EventKind::AppDown, "Photos", Some("http://a"));
        held(&db, EventKind::AppDown, "Photos", Some("http://a"));
        held(&db, EventKind::BackupFailed, "scheduled", None);
        assert!(take(&db, NIGHT + 60).unwrap().1.is_empty(), "still quiet");
        let (ids, told) = take(&db, MORNING).unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(told.len(), 2, "nothing for a place that missed nothing");
        assert_eq!(told[0].place, apps);
        assert_eq!(told[0].down, ["http://a"]);
        let text = &told[0].alert.message;
        assert!(text.starts_with("2 alerts were held back."), "{text}");
        assert_eq!(text.matches("Photos").count(), 1, "{text}");
        assert!(!text.contains("backup"), "not its kind: {text}");
        // The backup has worked since: nothing is still wrong there.
        assert_eq!(told[1].place, rest);
        let text = &told[1].alert.message;
        assert!(!text.contains("Still wrong"), "{text}");
        assert!(text.contains("problems among them are over"), "{text}");
        assert!(take(&db, MORNING + 60).unwrap().1.is_empty(), "once");
        put_back(&db, &ids).unwrap();
        assert_eq!(
            take(&db, MORNING + 120).unwrap().1.len(),
            2,
            "nobody got it"
        );
    }

    #[test]
    fn a_backup_that_keeps_failing_is_named_and_so_is_what_cannot_be_looked_at_again() {
        let db = db();
        place(&db, "all", &[EventKind::BackupFailed, EventKind::DeviceNew]);
        db.execute("UPDATE backup_settings SET last_problem = 'full'", [])
            .unwrap();
        held(&db, EventKind::BackupFailed, "scheduled", None);
        for n in 0..10 {
            held(&db, EventKind::DeviceNew, &format!("phone {n}"), None);
        }
        let (_, told) = take(&db, MORNING).unwrap();
        let text = &told[0].alert.message;
        assert!(text.contains(words::BACKUP_FAILED), "{text}");
        assert!(text.contains("phone 7"), "{text}");
        assert!(!text.contains("phone 8"), "{text}");
        assert!(text.contains("and 2 more"), "{text}");
    }

    #[test]
    fn switching_quiet_hours_off_tells_at_once_and_old_ones_are_no_news() {
        let db = db();
        place(&db, "all", &[EventKind::BackupFailed]);
        held(&db, EventKind::BackupFailed, "scheduled", None);
        assert!(quiet::set(&db, &quiet::Quiet::default()).unwrap());
        assert_eq!(take(&db, NIGHT + 60).unwrap().1.len(), 1);
        held(&db, EventKind::BackupFailed, "scheduled", None);
        assert!(take(&db, NIGHT + 3 * 86_400).unwrap().1.is_empty());
    }
}

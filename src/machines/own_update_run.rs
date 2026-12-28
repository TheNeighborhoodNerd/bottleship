//! Carries out what [`super::own_update`] keeps: asks each host in its turn,
//! takes what the hosts report, and tells Activity. A run goes on from
//! whatever ends the host before: its report, a refusal, or too long a
//! silence.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use ghostship_proto::ToGhostship;
use ghostship_proto::self_update::{
    Blocked, FEATURE_SELF_UPDATE, Kept, Outcome, PROGRESS_NAME, Request, Status,
    WORD_UPDATE_GHOSTSHIP,
};
use rusqlite::Connection;

use super::live::{Place, Reply};
use super::own_update::{self, End, Now, OwnUpdate, State};
use super::{Hub, Machine, own_update_words, progress, words};
use crate::auth::{AccountId, Event, Record, record};
use crate::db::{Db, DbError};

/// What each host last said about updating its Ghostship, on this
/// connection. In memory only: it says it again on every one.
static SAID: std::sync::LazyLock<Mutex<HashMap<Place, Status>>> =
    std::sync::LazyLock::new(Mutex::default);

fn said() -> std::sync::MutexGuard<'static, HashMap<Place, Status>> {
    SAID.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keeps what a host said, or forgets it as a new connection starts.
pub(super) fn keep_status(db: &Db, machine: &str, status: Option<Status>) {
    let place = (db.data_dir().to_path_buf(), machine.to_string());
    match status {
        Some(status) => said().insert(place, status.cleaned()),
        None => said().remove(&place),
    };
}

/// What a host's page can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// The button works.
    Ready(Status),
    /// The host has to allow it first, with its own code.
    AllowFirst(Status),
    /// It can't be done from here now, and why.
    Blocked(Status),
    /// A Ghostship from before the button.
    TooOld,
    /// Not on the line, or it hasn't said yet.
    Unknown,
}

/// Whether this Ghostship has the button at all.
pub fn has_it(machine: &Machine) -> bool {
    machine
        .features
        .iter()
        .any(|word| word == FEATURE_SELF_UPDATE)
}

impl Hub {
    pub fn own_update_offer(&self, machine: &Machine) -> Offer {
        if !machine.paired || !self.is_connected(&machine.id) {
            return Offer::Unknown;
        }
        if !has_it(machine) {
            return Offer::TooOld;
        }
        let Some(status) = said().get(&self.place(&machine.id)).cloned() else {
            return Offer::Unknown;
        };
        let allowed = machine
            .allowed
            .iter()
            .any(|word| word == WORD_UPDATE_GHOSTSHIP);
        match status.blocked {
            Some(Blocked::NotAllowed) => Offer::AllowFirst(status),
            Some(_) => Offer::Blocked(status),
            None if !allowed => Offer::AllowFirst(status),
            None => Offer::Ready(status),
        }
    }

    /// Where a host is in its update, for a page.
    pub fn own_update_now(&self, one: &OwnUpdate) -> Now {
        let told =
            progress::seen(&one.machine, PROGRESS_NAME, false).map(|seen| seen.progress.step);
        Now::of(told, self.is_connected(&one.machine))
    }

    async fn ask_own_update(&self, one: &OwnUpdate) -> Option<End> {
        let run = one.id;
        let asked = self
            .ask_reply(&one.machine, |id| {
                ToGhostship::SelfUpdate(Request {
                    at: crate::web::now(),
                    id,
                    run,
                    version: crate::VERSION.to_string(),
                })
            })
            .await;
        match asked {
            Ok(Reply::OwnUpdate(None)) => None,
            Ok(Reply::OwnUpdate(Some(why))) => Some(End::Refused(why)),
            Ok(_) => Some(End::Refused(Blocked::Other)),
            Err(super::Answer::NotConnected) => Some(End::NotAsked),
            // It may have started all the same: its report says so, or the
            // silence does.
            Err(_) => None,
        }
    }
}

/// Writes how one ended to Activity, as done by whoever pressed the button.
fn log(db: &Connection, one: &OwnUpdate, now: i64) -> rusqlite::Result<()> {
    let said = own_update_words::ended_log(one);
    record(
        db,
        now,
        Record::new(
            Event::SettingChanged,
            one.asked_by.map(AccountId::new),
            None,
        )
        .subject(words::LOG_SUBJECT)
        .change(&one.name, &said),
    )
}

/// The next host of a run, marked as being asked. None once whoever pressed
/// the button is no longer an admin: nothing more is done in their name.
fn take_next(db: &Connection, run: &str, now: i64) -> rusqlite::Result<Option<OwnUpdate>> {
    let Some(one) = own_update::next(db, run, now)? else {
        return Ok(None);
    };
    let still_admin = match one.asked_by {
        Some(account) => db.query_row(
            "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND role = 'admin')",
            [account],
            |row| row.get(0),
        )?,
        None => false,
    };
    if !still_admin {
        own_update::stop(db, run, now)?;
        return Ok(None);
    }
    Ok(own_update::asked(db, &one, now)?.then_some(one))
}

/// Asks the next host of a run; one that says no ends the run.
pub async fn carry_on(db: Db, run: String) {
    loop {
        let (asked_run, now) = (run.clone(), crate::web::now());
        let one = match db.call(move |db| take_next(db, &asked_run, now)).await {
            Ok(Some(one)) => one,
            Ok(None) => return,
            Err(error) => {
                eprintln!("Bottleship couldn't go on with updating Ghostship: {error}");
                return;
            }
        };
        progress::expect(&one.machine, PROGRESS_NAME, false);
        let Some(end) = Hub::new(db.clone()).ask_own_update(&one).await else {
            return;
        };
        progress::finish(&one.machine, PROGRESS_NAME, false);
        let ended = db
            .call(move |db| {
                let now = crate::web::now();
                if own_update::end(db, &one, end, None, now)? {
                    log(
                        db,
                        &OwnUpdate {
                            state: State::Ended(end),
                            ..one
                        },
                        now,
                    )?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = ended {
            eprintln!("Bottleship couldn't note how Ghostship's update ended: {error}");
            return;
        }
    }
}

/// Stores what a host says its last update did. Once stored, or when it is
/// none of ours, the answer that lets the host forget it.
pub(super) async fn take_outcome(
    db: &Db,
    machine: &str,
    outcome: Outcome,
) -> Result<ToGhostship, DbError> {
    let run = outcome.run;
    let id = machine.to_string();
    let ended = db
        .call(move |db| {
            let now = crate::web::now();
            let ended = own_update::reported(db, &id, outcome, now)?;
            if let Some(one) = &ended {
                log(db, one, now)?;
            }
            Ok(ended)
        })
        .await?;
    if let Some(one) = ended {
        progress::finish(machine, PROGRESS_NAME, false);
        tokio::spawn(carry_on(db.clone(), one.run));
    }
    Ok(ToGhostship::SelfUpdateKept(Kept {
        at: crate::web::now(),
        run,
    }))
}

/// A host is back on the line: if its update still goes on, what it says of
/// it is taken again (after Bottleship itself was restarted, too).
pub(super) async fn came_back(db: &Db, machine: &str) {
    let id = machine.to_string();
    let going = db
        .read(move |db| own_update::newest(db, &id))
        .await
        .is_ok_and(|one| one.is_some_and(|one| one.state == State::Going));
    if going && progress::seen(machine, PROGRESS_NAME, false).is_none() {
        progress::finish(machine, PROGRESS_NAME, false);
        progress::expect(machine, PROGRESS_NAME, false);
    }
}

/// Every minute: which hosts are on the line in their update, and which have
/// been away too long.
pub async fn keep_looking(db: Db) {
    let start = db
        .call(|db| own_update::after_a_start(db, crate::web::now()))
        .await;
    if let Err(error) = start {
        eprintln!("Bottleship couldn't look after Ghostship's updates: {error}");
    }
    let mut minutely = tokio::time::interval(Duration::from_secs(60));
    minutely.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        minutely.tick().await;
        let hub = Hub::new(db.clone());
        let lost = db
            .call(move |db| {
                let now = crate::web::now();
                let lost = own_update::look(db, |machine| hub.is_connected(machine), now)?;
                for one in &lost {
                    log(db, one, now)?;
                }
                Ok((lost, own_update::stalled(db)?))
            })
            .await;
        match lost {
            Ok((lost, stalled)) => {
                for one in lost {
                    progress::finish(&one.machine, PROGRESS_NAME, false);
                }
                // Asks the next host, or marks the rest as not started. Each
                // on its own: a slow answer doesn't hold up the looking.
                for run in stalled {
                    tokio::spawn(carry_on(db.clone(), run));
                }
            }
            Err(error) => eprintln!("Bottleship couldn't look at Ghostship's updates: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_run_goes_on_when_the_host_being_asked_is_removed() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        for id in ["machine-aa", "machine-bb"] {
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
                 VALUES (?1, ?1, 'h', '0.0.7', '', '', '', 1)",
                [id],
            )
            .unwrap();
        }
        let hosts = [
            ("machine-aa".to_owned(), Status::default()),
            ("machine-bb".to_owned(), Status::default()),
        ];
        own_update::begin(&db, "run", &hosts, None, 100).unwrap();
        let first = own_update::next(&db, "run", 101).unwrap().unwrap();
        assert!(own_update::asked(&db, &first, 101).unwrap());
        assert!(own_update::stalled(&db).unwrap().is_empty());
        db.execute("DELETE FROM machines WHERE id = 'machine-aa'", [])
            .unwrap();
        assert_eq!(own_update::stalled(&db).unwrap(), ["run"]);
        let second = own_update::next(&db, "run", 102).unwrap().unwrap();
        assert_eq!(second.machine, "machine-bb");
    }

    #[test]
    fn nothing_more_is_asked_in_the_name_of_someone_who_is_no_admin() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
             VALUES ('machine-aa', 'attic', 'h', '0.0.7', '', '', '', 1)",
            [],
        )
        .unwrap();
        let hosts = [("machine-aa".to_owned(), Status::default())];
        own_update::begin(&db, "run", &hosts, None, 100).unwrap();
        assert_eq!(take_next(&db, "run", 101).unwrap(), None);
        let kept = own_update::of_run(&db, "run").unwrap();
        assert_eq!(kept[0].state, State::NotStarted);
    }
}

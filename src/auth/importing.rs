//! Importing a service's people (f54 Jellyfin, f55 Plex).
//!
//! In two steps: first what an import would do, which changes nothing, for
//! the admin to look at; then, once they say yes, exactly that and no more.
//! The second step runs on its own, one person at a time, so the page can
//! show how far it has got. Where it stands is kept in memory: a restart in
//! the middle leaves the people already added, and importing again adds the
//! rest.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::Connection;

use super::activity::{self, Event, Record};
use super::external::{Person, Service, account_for, make_account};
use super::service::{
    Auth, AuthError, check_username, end_all_sessions, look_alike_key, name_taken,
};
use super::{AccountId, secrets::new_token};
use crate::plex;

/// How long an admin has to say yes before the list must be fetched again.
const WAITS_SECONDS: i64 = 15 * 60;

/// What importing a service's people did, or would do (f54, f55, J6). Names
/// are sorted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportReport {
    /// Made as Users, linked to their id at the service.
    pub added: Vec<String>,
    /// Already in Bottleship (linked earlier): left as they are.
    pub already: usize,
    /// A Bottleship account that isn't from the service has the name: never
    /// linked.
    pub name_taken: Vec<String>,
    /// Disabled at the service (Jellyfin only): not added (they couldn't
    /// sign in). Linked accounts that are disabled now are signed out.
    pub disabled: Vec<String>,
    /// The service's name for them breaks Bottleship's rules: not added.
    pub bad_name: Vec<String>,
    /// Names whose spaces were tidied, as (the service's, Bottleship's):
    /// "John  Smith" → "John Smith". Listed before the admin says yes.
    pub cleaned: Vec<(String, String)>,
    /// Bottleship accounts from the service whose person is gone (deleted at
    /// Jellyfin, or no longer shared with by Plex): kept, signed out, for an
    /// admin to delete if they want.
    pub gone: Vec<String>,
}

impl ImportReport {
    fn sort(&mut self) {
        for list in [
            &mut self.added,
            &mut self.name_taken,
            &mut self.disabled,
            &mut self.bad_name,
            &mut self.gone,
        ] {
            list.sort();
        }
        self.cleaned.sort();
    }
}

/// An import worked out but not done: shown to the admin first.
#[derive(Debug, Clone)]
struct Plan {
    people: Vec<Person>,
    /// The service's ids of the linked people it no longer has.
    gone: Vec<String>,
    /// What it would do.
    would: ImportReport,
    /// Bottleship accounts it would sign out because the service has
    /// disabled the person.
    blocked: Vec<String>,
}

/// Where an admin's import stands.
#[derive(Debug, Clone)]
pub enum ImportStage {
    /// Waiting for the admin's yes.
    Asking {
        would: ImportReport,
        /// Accounts signed out because they are disabled at the service.
        blocked: Vec<String>,
        /// Goes back with the yes, so it is a yes to this list.
        token: String,
    },
    Running {
        done: usize,
        total: usize,
    },
    Done(ImportReport),
    /// It stopped on a problem after adding this many.
    Failed {
        added: usize,
    },
}

#[derive(Debug, Clone)]
enum Stage {
    Asking {
        plan: Plan,
        token: String,
        made_at: i64,
    },
    Running {
        done: usize,
        total: usize,
    },
    Done(ImportReport),
    Failed {
        added: usize,
    },
}

/// The imports under way or just finished: the latest one per admin.
#[derive(Clone, Default)]
pub(super) struct Imports(Arc<Mutex<HashMap<i64, (Service, Stage)>>>);

impl Imports {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<i64, (Service, Stage)>) -> T) -> T {
        work(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn set(&self, who: AccountId, service: Service, stage: Stage) {
        self.with(|all| all.insert(who.get(), (service, stage)));
    }
}

/// Jellyfin's users as people to import.
fn jellyfin_people(users: &[crate::jellyfin::JellyfinUser]) -> Vec<Person> {
    users
        .iter()
        .map(|user| Person::from_jellyfin(user.id.clone(), &user.name, user.disabled))
        .collect()
}

/// The people a Plex server is shared with as people to import.
fn plex_people(users: &[plex::PlexUser]) -> Vec<Person> {
    users
        .iter()
        .map(|user| Person {
            id: user.id.to_string(),
            name: user.username.clone(),
            disabled: false,
            cleaned_from: None,
        })
        .collect()
}

/// What an import does about one person.
enum Verdict {
    Already(AccountId),
    Disabled,
    BadName,
    NameTaken,
    /// An account Bottleship made at the service for one of its own members
    /// (App access, "Add account"): not a person to add, and no name clash.
    MadeHere,
    New,
}

/// Whether the person at Jellyfin is an account Bottleship made there: its
/// id is the one Jellyfin gave when the account was made.
fn made_by_us(db: &Connection, service: Service, person: &Person) -> rusqlite::Result<bool> {
    if service != Service::Jellyfin {
        return Ok(false);
    }
    let wanted = person.id.replace('-', "").to_lowercase();
    db.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM app_accounts a
             JOIN app_connections c ON c.id = a.connection_id
             WHERE c.kind = 'jellyfin' AND lower(replace(a.app_id, '-', '')) = ?1)",
        [wanted],
        |row| row.get(0),
    )
}

fn verdict(db: &Connection, service: Service, person: &Person) -> rusqlite::Result<Verdict> {
    Ok(
        if let Some(id) = account_for(db, service.key(), &person.id)? {
            Verdict::Already(id)
        } else if made_by_us(db, service, person)? {
            Verdict::MadeHere
        } else if person.disabled {
            Verdict::Disabled
        } else if check_username(&person.name, super::external::spaces_for(service)).is_err() {
            Verdict::BadName
        } else if name_taken(db, &person.name)? {
            Verdict::NameTaken
        } else {
            Verdict::New
        },
    )
}

fn make_plan(db: &Connection, service: Service, people: Vec<Person>) -> Result<Plan, AuthError> {
    let mut would = ImportReport::default();
    let mut blocked = Vec::new();
    let mut coming: Vec<String> = Vec::new();
    let username = |id: AccountId| {
        db.query_row(
            "SELECT username FROM accounts WHERE id = ?1",
            [id.get()],
            |row| row.get::<_, String>(0),
        )
    };
    for person in &people {
        let name = person.name.clone();
        match verdict(db, service, person)? {
            Verdict::Already(id) => {
                would.already += 1;
                if person.disabled {
                    blocked.push(username(id)?);
                }
            }
            Verdict::MadeHere => would.already += 1,
            Verdict::Disabled => would.disabled.push(name),
            Verdict::BadName => would.bad_name.push(name),
            Verdict::NameTaken => would.name_taken.push(name),
            Verdict::New => {
                // Two people at the service can have names Bottleship
                // counts as the same: the first gets it.
                let key = look_alike_key(&name);
                if coming.contains(&key) {
                    would.name_taken.push(name);
                } else {
                    coming.push(key);
                    if let Some(theirs) = &person.cleaned_from {
                        would.cleaned.push((theirs.clone(), name.clone()));
                    }
                    would.added.push(name);
                }
            }
        }
    }
    let linked: Vec<(String, String)> = db
        .prepare(
            "SELECT a.username, l.subject FROM account_logins l
             JOIN accounts a ON a.id = l.account_id WHERE l.service = ?1",
        )?
        .query_map([service.key()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut gone = Vec::new();
    for (name, id) in linked {
        if !people.iter().any(|person| person.id == id) {
            would.gone.push(name);
            gone.push(id);
        }
    }
    would.sort();
    blocked.sort();
    Ok(Plan {
        people,
        gone,
        would,
        blocked,
    })
}

impl Auth {
    /// Works out what importing Jellyfin's users would do, for this admin
    /// to look at. Changes nothing.
    pub async fn plan_jellyfin_import(
        &self,
        who: &super::AdminSession,
        users: &[crate::jellyfin::JellyfinUser],
        now: i64,
    ) -> Result<(), AuthError> {
        self.ask_first(who, Service::Jellyfin, jellyfin_people(users), now)
            .await
    }

    /// As [`Auth::plan_jellyfin_import`], for the people a Plex server is
    /// shared with.
    pub async fn plan_plex_import(
        &self,
        who: &super::AdminSession,
        users: &[plex::PlexUser],
        now: i64,
    ) -> Result<(), AuthError> {
        self.ask_first(who, Service::Plex, plex_people(users), now)
            .await
    }

    async fn ask_first(
        &self,
        who: &super::AdminSession,
        service: Service,
        people: Vec<Person>,
        now: i64,
    ) -> Result<(), AuthError> {
        let plan = self
            .read(move |db, _| make_plan(db, service, people))
            .await?;
        let token = new_token()?;
        self.imports.with(|all| {
            // One at a time: a running import is left to finish.
            if matches!(
                all.get(&who.account_id().get()),
                Some((_, Stage::Running { .. }))
            ) {
                return;
            }
            all.insert(
                who.account_id().get(),
                (
                    service,
                    Stage::Asking {
                        plan,
                        token,
                        made_at: now,
                    },
                ),
            );
        });
        Ok(())
    }

    /// Where this admin's import stands. `None`: there is none, or the list
    /// waited too long for a yes.
    pub fn import_stage(
        &self,
        who: &super::AdminSession,
        now: i64,
    ) -> Option<(Service, ImportStage)> {
        self.imports.with(|all| {
            let (service, stage) = all.get(&who.account_id().get())?;
            let stage = match stage {
                Stage::Asking { made_at, .. } if now - made_at > WAITS_SECONDS => return None,
                Stage::Asking { plan, token, .. } => ImportStage::Asking {
                    would: plan.would.clone(),
                    blocked: plan.blocked.clone(),
                    token: token.clone(),
                },
                Stage::Running { done, total } => ImportStage::Running {
                    done: *done,
                    total: *total,
                },
                Stage::Done(report) => ImportStage::Done(report.clone()),
                Stage::Failed { added } => ImportStage::Failed { added: *added },
            };
            Some((*service, stage))
        })
    }

    /// The admin's yes to the list with this token: starts the import.
    /// Anything else (an older list, a second click) changes nothing.
    pub fn start_import(&self, who: &super::AdminSession, token: &str, from: IpAddr, now: i64) {
        let actor = who.account_id();
        let started = self.imports.with(|all| {
            let entry = all.get_mut(&actor.get())?;
            let Stage::Asking {
                plan,
                token: wanted,
                made_at,
            } = &entry.1
            else {
                return None;
            };
            if wanted != token || now - made_at > WAITS_SECONDS {
                return None;
            }
            let plan = plan.clone();
            entry.1 = Stage::Running {
                done: 0,
                total: plan.would.added.len(),
            };
            Some((entry.0, plan))
        });
        let Some((service, plan)) = started else {
            return;
        };
        let auth = self.clone();
        tokio::spawn(async move {
            let total = plan.would.added.len();
            let imports = auth.imports.clone();
            let work = tokio::spawn(async move {
                let progress = auth.imports.clone();
                auth.carry_out(actor, service, plan, from, now, move |done| {
                    progress.set(actor, service, Stage::Running { done, total });
                })
                .await
            });
            // A task of its own, so even a panic ends as "it stopped".
            let stage = match work.await {
                Ok(Ok(report)) => Stage::Done(report),
                ended => {
                    if let Ok(Err(error)) = ended {
                        eprintln!("Importing people stopped: {error}");
                    }
                    let added = imports.with(|all| match all.get(&actor.get()) {
                        Some((_, Stage::Running { done, .. })) => *done,
                        _ => 0,
                    });
                    Stage::Failed { added }
                }
            };
            imports.set(actor, service, stage);
        });
    }

    /// Imports Jellyfin's users (f54) without asking first: adds the ones
    /// not in Bottleship yet, as Users. Changes nothing about accounts
    /// already there and deletes nothing; no password is copied, ever.
    pub async fn import_jellyfin(
        &self,
        who: &super::AdminSession,
        users: &[crate::jellyfin::JellyfinUser],
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        self.import_people(who, Service::Jellyfin, jellyfin_people(users), from, now)
            .await
    }

    /// As [`Auth::import_jellyfin`], for the people a Plex server is shared
    /// with (f55). Accounts from Plex that are no longer shared with are
    /// signed out and listed as gone.
    pub async fn import_plex(
        &self,
        who: &super::AdminSession,
        users: &[plex::PlexUser],
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        self.import_people(who, Service::Plex, plex_people(users), from, now)
            .await
    }

    async fn import_people(
        &self,
        who: &super::AdminSession,
        service: Service,
        people: Vec<Person>,
        from: IpAddr,
        now: i64,
    ) -> Result<ImportReport, AuthError> {
        let plan = self
            .read(move |db, _| make_plan(db, service, people))
            .await?;
        self.carry_out(who.account_id(), service, plan, from, now, |_| {})
            .await
    }

    /// Does what the plan says, calling `progress` with how many people
    /// have been added so far. Each person is looked at again first:
    /// somebody may have taken a name since.
    async fn carry_out(
        &self,
        actor: AccountId,
        service: Service,
        plan: Plan,
        from: IpAddr,
        now: i64,
        progress: impl Fn(usize),
    ) -> Result<ImportReport, AuthError> {
        let mut report = ImportReport::default();
        for person in plan.people {
            let name = person.name.clone();
            let found = self
                .run(move |db, _| {
                    let found = verdict(db, service, &person)?;
                    match &found {
                        Verdict::Already(id) if person.disabled => {
                            // Disabled at the service since: their browsers go too.
                            end_all_sessions(db, id.get())?;
                        }
                        Verdict::New => {
                            make_account(
                                db,
                                service,
                                service.key(),
                                &person.id,
                                &person.name,
                                Some(from),
                                now,
                            )?;
                        }
                        _ => {}
                    }
                    Ok(found)
                })
                .await?;
            match found {
                Verdict::Already(_) | Verdict::MadeHere => report.already += 1,
                Verdict::Disabled => report.disabled.push(name),
                Verdict::BadName => report.bad_name.push(name),
                Verdict::NameTaken => report.name_taken.push(name),
                Verdict::New => {
                    report.added.push(name);
                    progress(report.added.len());
                }
            }
        }
        report.gone = plan.would.gone;
        report.sort();
        let counts = format!(
            "{} added, {} already here, {} not linked (name taken)",
            report.added.len(),
            report.already,
            report.name_taken.len()
        );
        let gone = plan.gone;
        self.run(move |db, _| {
            for external_id in &gone {
                // Gone from the service: kept, but signed out everywhere.
                if let Some(id) = account_for(db, service.key(), external_id)? {
                    end_all_sessions(db, id.get())?;
                }
            }
            let event = match service {
                Service::Jellyfin => Event::JellyfinImported,
                Service::Plex | Service::Provider => Event::PlexImported,
            };
            activity::record(
                db,
                now,
                Record::new(event, Some(actor), Some(from)).change("", &counts),
            )?;
            Ok(())
        })
        .await?;
        Ok(report)
    }
}

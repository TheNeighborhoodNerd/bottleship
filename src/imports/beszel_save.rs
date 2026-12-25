//! Saving what an admin chose of Beszel's setup ([`super::beszel`]), all of
//! it or nothing: limits for hosts, or kept for those still to be added,
//! network monitors as status checks, and the places alerts go.

use std::collections::HashSet;

use rusqlite::Connection;

use super::beszel::Host;
use crate::alerts::{self, Destination};
use crate::auth::{AccountId, GitSealer};
use crate::events::EventKind;
use crate::hub_site::HubSiteId;
use crate::machines::{self, limits, waiting_limits};
use crate::uptime::kuma::{self, KumaCheck, Made, Planned};

/// Where a Beszel host's limits go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// This host of Bottleship's.
    Machine(String),
    /// They wait until a host with its name is added.
    Later,
}

/// What was chosen. No `Debug`: `places` hold tokens.
pub struct Chosen {
    pub hosts: Vec<(Host, To)>,
    /// The ticked checks, with what was shown for each.
    pub checks: Vec<KumaCheck>,
    pub reviewed: Vec<Planned>,
    pub forbidden: HashSet<(String, u16)>,
    pub places: Vec<String>,
}

pub struct With<'a> {
    pub who: AccountId,
    pub sealer: &'a GitSealer,
    /// The alerts a new place gets.
    pub kinds: &'a [EventKind],
    pub site: HubSiteId,
    pub now: i64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Done {
    /// Hosts whose limits were set.
    pub limits: usize,
    pub made: Made,
    pub places: usize,
    /// Hosts still to be added: name, address, and whether limits wait.
    pub missing: Vec<(String, String, bool)>,
    /// Hosts whose limits couldn't be set, by Beszel's name.
    pub refused: Vec<String>,
}

impl Done {
    pub fn checks(&self) -> usize {
        self.made.apps.len() + self.made.checks.len()
    }

    /// Whether anything in Bottleship is different now.
    pub fn changed(&self) -> bool {
        self.limits + self.checks() + self.places > 0
            || self.missing.iter().any(|(_, _, waits)| *waits)
    }
}

/// Destinations already saved, opened, so one isn't added twice.
pub fn places_here(db: &Connection, sealer: &GitSealer) -> rusqlite::Result<Vec<Destination>> {
    let mut here = Vec::new();
    for saved in alerts::list(db)? {
        here.extend(alerts::opened(db, sealer, saved.id)?);
    }
    Ok(here)
}

/// Call in a transaction. `None`: an address couldn't be sealed, so roll back.
pub fn save(db: &Connection, chosen: &Chosen, with: &With<'_>) -> rusqlite::Result<Option<Done>> {
    let mut done = Done::default();
    let co_admin = crate::auth::co_admin_name(db, with.who)?.is_some();
    let mut given: HashSet<&str> = HashSet::new();
    for (host, to) in &chosen.hosts {
        match to {
            To::Machine(id) => {
                if host.limits.is_empty() {
                    continue;
                }
                // A Co-Admin can't change the owner's own hosts (#211), and
                // two of Beszel's hosts can't be one here.
                let owners = machines::made_by_owner(db, id)?;
                if owners.is_none()
                    || (co_admin && owners == Some(true))
                    || !given.insert(id.as_str())
                {
                    done.refused.push(host.name.clone());
                    continue;
                }
                for limit in &host.limits {
                    limits::set_with(db, id, limit.kind, limit.pair, limit.minutes)?;
                }
                waiting_limits::forget(db, &host.name)?;
                done.limits += 1;
            }
            To::Later => {
                let waiting: Vec<_> = host
                    .limits
                    .iter()
                    .map(|limit| (limit.kind, limit.pair, limit.minutes))
                    .collect();
                waiting_limits::keep(db, &host.name, &waiting, with.who)?;
                done.missing
                    .push((host.name.clone(), host.address.clone(), !waiting.is_empty()));
            }
        }
    }
    done.made = kuma::apply(
        db,
        &chosen.checks,
        &chosen.reviewed,
        &chosen.forbidden,
        with.site,
        with.now,
    )?;
    let mut here = places_here(db, with.sealer)?;
    for address in &chosen.places {
        let Some(place) = Destination::parse(address) else {
            continue;
        };
        if here.contains(&place) {
            continue;
        }
        if !alerts::add_sealed(db, with.sealer, &place, address, with.kinds, with.now)? {
            return Ok(None);
        }
        done.places += 1;
        here.push(place);
    }
    Ok(Some(done))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::imports::beszel::Limit;
    use crate::machines::limits::{Kind, Pair};

    const CPU: Pair = Pair {
        warning: 70.0,
        critical: 95.0,
    };

    fn host(name: &str) -> Host {
        Host {
            name: name.into(),
            address: "192.168.1.22".into(),
            limits: vec![Limit {
                kind: Kind::Cpu,
                pair: CPU,
                minutes: 5,
            }],
            ..Host::default()
        }
    }

    /// The owner is 1, a Co-Admin 2.
    fn database() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, owner, created_at)
             VALUES (1, 'Sam', 'sam', 'x', 'admin', 1, 0), (2, 'Alex', 'alex', 'x', 'admin', 0, 0);",
        )
        .unwrap();
        db
    }

    fn run(db: &Connection, who: i64, hosts: Vec<(Host, To)>, places: &[&str]) -> Done {
        run_with(&GitSealer::for_tests(), db, who, hosts, places)
    }

    fn run_with(
        sealer: &GitSealer,
        db: &Connection,
        who: i64,
        hosts: Vec<(Host, To)>,
        places: &[&str],
    ) -> Done {
        let chosen = Chosen {
            hosts,
            checks: Vec::new(),
            reviewed: Vec::new(),
            forbidden: HashSet::new(),
            places: places.iter().map(|place| (*place).to_string()).collect(),
        };
        let with = With {
            who: AccountId::new(who),
            sealer,
            kinds: &[EventKind::MachineWarning],
            site: HubSiteId::MAIN,
            now: 10,
        };
        save(db, &chosen, &with).unwrap().unwrap()
    }

    fn cpu(db: &Connection, machine: &str) -> Pair {
        limits::get(db, machine).unwrap().cpu
    }

    fn waiting(db: &Connection) -> i64 {
        db.query_row("SELECT COUNT(*) FROM waiting_limits", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn limits_go_to_the_chosen_host_or_wait_for_it() {
        let db = database();
        let (nas, _) = machines::add(&db, "nas", 0).unwrap().unwrap();
        let done = run(
            &db,
            1,
            vec![
                (host("storage"), To::Machine(nas.clone())),
                (host("again"), To::Machine(nas.clone())),
                (host("gone"), To::Machine("no such host".into())),
                (host("Hall-Pi"), To::Later),
            ],
            &[],
        );
        assert_eq!(done.limits, 1);
        assert_eq!(done.refused, ["again", "gone"]);
        assert_eq!(
            done.missing,
            [("Hall-Pi".to_string(), "192.168.1.22".to_string(), true)]
        );
        assert_eq!(cpu(&db, &nas), CPU);
        assert_eq!(limits::get(&db, &nas).unwrap().minutes(Kind::Cpu), 5);
        // Another host leaves them where they are; the one with that name,
        // in any case, gets them.
        let (other, _) = machines::add(&db, "hall", 0).unwrap().unwrap();
        assert_eq!(cpu(&db, &other), Kind::Cpu.standard());
        assert_eq!(waiting(&db), 1);
        let (pi, _) = machines::add(&db, "hall-pi", 0).unwrap().unwrap();
        assert_eq!(cpu(&db, &pi), CPU);
        assert_eq!(waiting(&db), 0);
    }

    /// #211: a Co-Admin can't change the owner's hosts, not by waiting either.
    #[test]
    fn a_co_admin_leaves_the_owners_hosts_alone() {
        let db = database();
        let owner = Some(AccountId::new(1));
        let co_admin = Some(AccountId::new(2));
        let (nas, _) = machines::add_by(&db, "nas", owner, 0).unwrap().unwrap();
        let done = run(
            &db,
            2,
            vec![
                (host("nas"), To::Machine(nas.clone())),
                (host("pi"), To::Later),
                (host("attic"), To::Later),
            ],
            &[],
        );
        assert_eq!((done.limits, done.refused.len()), (0, 1));
        assert_eq!(cpu(&db, &nas), Kind::Cpu.standard());
        let (pi, _) = machines::add_by(&db, "pi", owner, 0).unwrap().unwrap();
        assert_eq!(cpu(&db, &pi), Kind::Cpu.standard());
        let (attic, _) = machines::add_by(&db, "attic", co_admin, 0)
            .unwrap()
            .unwrap();
        assert_eq!(cpu(&db, &attic), CPU);
    }

    #[test]
    fn a_place_is_sealed_and_added_once() {
        let db = database();
        let places = [
            "ntfys://tk_secret@ntfy.example.com/alerts",
            "mailto:sam@example.com",
        ];
        // One key for all of it: every `for_tests` makes its own.
        let sealer = GitSealer::for_tests();
        assert_eq!(run_with(&sealer, &db, 1, Vec::new(), &places).places, 2);
        assert!(!run_with(&sealer, &db, 1, Vec::new(), &places).changed());
        let kept: Vec<(String, Vec<u8>)> = db
            .prepare("SELECT shown, sealed FROM alert_destinations")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kept.len(), 2);
        for (shown, sealed) in kept {
            assert!(!shown.contains("secret"), "{shown}");
            assert!(!sealed.windows(9).any(|part| part == b"tk_secret"));
        }
        let opened = places_here(&db, &sealer).unwrap();
        assert!(opened.contains(&Destination::parse(places[0]).unwrap()));
    }
}

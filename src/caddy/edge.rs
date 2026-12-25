//! Edge security (roadmap step 28, `s49`): noticing requests that try to get
//! around the owner's Caddy, and telling the admins.
//!
//! Bottleship already refuses them (online, anything without Caddy's key;
//! at home, anything that looks like it came from the internet or through a
//! proxy). 2026-11-18: keep refusing (letting them in would undo the
//! security), and say so. Each refusal of that kind is counted here, in
//! memory, and written at most once a minute, so a flood can't fill the
//! disk: one row per kind and address, the 50 most recent kept.

use std::collections::HashMap;
use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::Caddy;
use crate::auth::AuthError;

/// How many rows are kept for each kind, newest first. Each kind has its own
/// room, so a flood of one (anyone can send a proxy's headers through Caddy)
/// can't push out another (a leaked key) (review, 2026-11-18).
pub const KEPT: i64 = 10;
/// How many different addresses of one kind are held in memory between
/// writes. More than that in one minute is a flood: later new addresses
/// wait for the next minute (the ones already held keep counting).
const HELD: usize = 30;
/// How often what was counted is written.
pub const EVERY_SECONDS: u64 = 60;

/// A sign of a way around Caddy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// Online, and a request arrived without Caddy's key: Bottleship's port
    /// reached directly, or another proxy pointed at it.
    NotThroughCaddy,
    /// The right key, from an address that isn't on the home network: the
    /// key has leaked, or a proxy elsewhere holds it.
    KeyFromOutside,
    /// The key, without the rest of what Bottleship's snippet sends.
    BrokenHeaders,
    /// Through Caddy, carrying headers only a proxy before Caddy adds.
    ProxyBeforeCaddy,
    /// Home-network mode, and a request came through a proxy.
    ProxyAtHome,
    /// Home-network mode, and a request came from the internet.
    OutsideAtHome,
    /// Home-network mode, and a request used a public name.
    PublicNameAtHome,
}

impl EdgeKind {
    pub const ALL: [Self; 7] = [
        Self::NotThroughCaddy,
        Self::KeyFromOutside,
        Self::BrokenHeaders,
        Self::ProxyBeforeCaddy,
        Self::ProxyAtHome,
        Self::OutsideAtHome,
        Self::PublicNameAtHome,
    ];

    /// How it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::NotThroughCaddy => "not_through_caddy",
            Self::KeyFromOutside => "key_from_outside",
            Self::BrokenHeaders => "broken_headers",
            Self::ProxyBeforeCaddy => "proxy_before_caddy",
            Self::ProxyAtHome => "proxy_at_home",
            Self::OutsideAtHome => "outside_at_home",
            Self::PublicNameAtHome => "public_name_at_home",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// One kind of request from one address, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeEvent {
    pub kind: EdgeKind,
    pub address: String,
    pub first_at: i64,
    pub last_at: i64,
    pub count: i64,
    /// Whether an admin marked it seen (and nothing new came since).
    pub seen: bool,
}

/// What was counted since the last write.
#[derive(Debug, Default)]
pub struct Counted(HashMap<(EdgeKind, IpAddr), (i64, i64, i64)>);

impl Counted {
    fn note(&mut self, kind: EdgeKind, address: IpAddr, now: i64) {
        let held = self
            .0
            .keys()
            .filter(|(held_kind, _)| *held_kind == kind)
            .count();
        match self.0.get_mut(&(kind, address)) {
            Some((_, last, count)) => {
                *last = now;
                *count = count.saturating_add(1);
            }
            None if held < HELD => {
                self.0.insert((kind, address), (now, now, 1));
            }
            None => {}
        }
    }
}

impl Caddy {
    /// Counts a request that tried to get around Caddy. Cheap: memory only.
    pub fn note_edge(&self, kind: EdgeKind, address: IpAddr, now: i64) {
        if let Ok(mut counted) = self.edge.lock() {
            counted.note(kind, address.to_canonical(), now);
        }
    }

    /// Writes what was counted since the last time.
    pub async fn write_edge_notes(&self) -> Result<(), AuthError> {
        let taken = match self.edge.lock() {
            Ok(mut counted) => std::mem::take(&mut counted.0),
            Err(_) => return Ok(()),
        };
        if taken.is_empty() {
            return Ok(());
        }
        self.run(move |db| {
            for ((kind, address), (first, last, count)) in &taken {
                add(db, *kind, &address.to_string(), *first, *last, *count)?;
            }
            db.execute(
                "DELETE FROM edge_events WHERE rowid IN (
                     SELECT rowid FROM (
                         SELECT rowid, ROW_NUMBER() OVER (
                             PARTITION BY kind ORDER BY last_at DESC, rowid DESC) AS place
                         FROM edge_events)
                     WHERE place > ?1)",
                [KEPT],
            )?;
            Ok(())
        })
        .await
    }

    /// Everything kept, newest first.
    pub async fn edge_events(&self) -> Result<Vec<EdgeEvent>, AuthError> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT kind, address, first_at, last_at, count, seen_at IS NOT NULL
                 FROM edge_events ORDER BY last_at DESC, rowid DESC",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            })?;
            let mut found = Vec::new();
            for row in rows {
                let (kind, address, first_at, last_at, count, seen) = row?;
                if let Some(kind) = EdgeKind::from_key(&kind) {
                    found.push(EdgeEvent {
                        kind,
                        address,
                        first_at,
                        last_at,
                        count,
                        seen,
                    });
                }
            }
            Ok(found)
        })
        .await
    }

    /// "A proxy stands before my Caddy on purpose" (the owner's Cloudflare,
    /// say): such visits still never count as home, but aren't warned about.
    pub async fn set_front_proxy_expected(
        &self,
        who: &crate::auth::TwoStepAdminSession,
        on: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        self.save_front_proxy_expected(super::Asker::admin(who, from), on, now)
            .await
    }

    pub(super) async fn save_front_proxy_expected(
        &self,
        who: super::Asker,
        on: bool,
        now: i64,
    ) -> Result<(), AuthError> {
        self.run(move |db| {
            let before = super::read(db, super::FRONT_PROXY_SETTING)?.as_deref() == Some("1");
            if before != on {
                super::write(db, super::FRONT_PROXY_SETTING, if on { "1" } else { "0" })?;
                let words = |on: bool| if on { "expected" } else { "warned about" };
                who.record(
                    db,
                    now,
                    crate::auth::Event::SettingChanged,
                    super::FRONT_PROXY_SETTING,
                    Some((words(before), words(on))),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// Marks everything kept as seen, in the activity log too. New requests
    /// of the same kind from the same address bring it back.
    pub async fn mark_edge_seen(
        &self,
        who: &crate::auth::TwoStepAdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            let marked = db.execute(
                "UPDATE edge_events SET seen_at = ?1 WHERE seen_at IS NULL",
                [now],
            )?;
            if marked > 0 {
                crate::auth::record_admin_change(
                    db,
                    now,
                    &who,
                    crate::auth::Event::SettingChanged,
                    "edge_warnings_seen",
                    None,
                    from,
                )?;
            }
            Ok(())
        })
        .await
    }
}

fn add(
    db: &Connection,
    kind: EdgeKind,
    address: &str,
    first: i64,
    last: i64,
    count: i64,
) -> rusqlite::Result<()> {
    let new: bool = db
        .prepare("SELECT 1 FROM edge_events WHERE kind = ?1 AND address = ?2 AND seen_at IS NULL")?
        .query_row((kind.key(), address), |_| Ok(()))
        .optional()?
        .is_none();
    if new {
        // Step 29: a new warning (or one back after being marked seen).
        crate::events::record(db, crate::events::EventKind::EdgeWarning, kind.key(), last)?;
    }
    db.execute(
        "INSERT INTO edge_events (kind, address, first_at, last_at, count)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (kind, address) DO UPDATE SET
             last_at = max(last_at, excluded.last_at),
             count = min(count + excluded.count, 1000000000),
             seen_at = NULL",
        (kind.key(), address, first, last, count),
    )?;
    Ok(())
}

/// Writes what was counted once a minute, for as long as Bottleship runs.
pub async fn keep_writing(caddy: Caddy) {
    let mut last_look = 0;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(EVERY_SECONDS)).await;
        if let Err(error) = caddy.write_edge_notes().await {
            eprintln!("Bottleship could not save what it noticed at its edge: {error}");
        }
        if let Err(error) = caddy.forget_old_key(crate::web::now()).await {
            eprintln!("Bottleship could not tidy Caddy's old key: {error}");
        }
        if let Err(error) = caddy.watch_tunnel(&mut last_look, crate::web::now()).await {
            eprintln!("Bottleship could not check where the tunnel arrives from: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn every_kind_has_one_stored_name() {
        for kind in EdgeKind::ALL {
            assert_eq!(EdgeKind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(EdgeKind::from_key("nope"), None);
    }

    #[test]
    fn a_flood_of_new_addresses_is_held_to_a_limit() {
        let mut counted = Counted::default();
        let first: IpAddr = "192.168.104.1".parse().unwrap();
        counted.note(EdgeKind::NotThroughCaddy, first, 1);
        for n in 0..10_000u32 {
            let address = IpAddr::from(std::net::Ipv4Addr::from(0x0b00_0000 + n));
            counted.note(EdgeKind::NotThroughCaddy, address, 2);
        }
        assert_eq!(counted.0.len(), HELD);
        // Another kind still has its own room.
        counted.note(EdgeKind::KeyFromOutside, first, 4);
        assert_eq!(counted.0.len(), HELD + 1);
        // One already held keeps counting.
        counted.note(EdgeKind::NotThroughCaddy, first, 3);
        assert_eq!(
            counted.0.get(&(EdgeKind::NotThroughCaddy, first)),
            Some(&(1, 3, 2))
        );
    }
}

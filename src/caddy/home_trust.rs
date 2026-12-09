//! Telling home from outside once Bottleship is online (security review,
//! 2026-11-13; "enforce if possible, otherwise warn and detect").
//!
//! Online, everything arrives through the owner's proxy, and Bottleship learns the
//! visitor's address from it. Most set-ups report the real address. Some
//! report a local one for everybody: rootless Podman's port forwarding,
//! Docker's userland proxy, routers that rewrite forwarded traffic. Then
//! every visitor from the internet would look like they're at home, and
//! "home network only" would open to the internet.
//!
//! Bottleship can't see the network, so it doesn't guess:
//!
//! - **Enforced:** through a proxy, a home address only counts as home once
//!   the **outside check** passed for that proxy ([`HomeTrust::Trusted`]).
//!   Until then, "home network only" apps and dashboards stay shut to
//!   visits through the proxy, and "admin pages from home only" can't be
//!   switched on. (Visits straight to Bottleship on the home network, before
//!   going online, are checked on their own and unaffected.)
//! - **The outside check:** an admin opens a one-time link on a phone using
//!   mobile data (not the home Wi-Fi). If Bottleship sees a home address for that
//!   visit, the set-up can't tell home from outside ([`HomeTrust::Distrusted`]).
//! - **Detected:** a proxy that reports its own address as the visitor's
//!   is reporting itself, not the visitor: trust is withdrawn at once. A
//!   visitor address that looks like a router or a container network's
//!   gateway (`x.x.x.1` next to the proxy) is shown as a warning.
//! - **Shown:** the Caddy page lists the last addresses seen through the
//!   proxy, marked home or outside, so the owner can see for themselves.
//!
//! Withdrawing trust also switches "admin pages from home only" off, so it
//! can't lock the admins out (the Caddy page, where the check is started,
//! is an admin page).

use std::collections::VecDeque;
use std::net::IpAddr;

use sha2::{Digest, Sha256};

use super::{ADMIN_HOME_ONLY_SETTING, Caddy, new_key, read, write};
use crate::auth::{AuthError, Event, TwoStepAdminSession, record_admin_change};
use crate::net::{Arrival, Network, Proxy, is_home_address};

const HOME_TRUST_SETTING: &str = "home_trust";
const OUTSIDE_CHECK_SETTING: &str = "outside_check";
/// How long an outside-check link works.
pub const OUTSIDE_CHECK_SECONDS: i64 = 15 * 60;
/// Where the phone opens the outside check.
pub const OUTSIDE_CHECK_PATH: &str = "/outside-check";
/// How many recent visitor addresses the Caddy page shows.
pub const RECENT_VISITS: usize = 10;

/// Whether Bottleship believes the home addresses its proxy reports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HomeTrust {
    /// No outside check yet: home addresses through the proxy don't count.
    #[default]
    NotChecked,
    /// The outside check passed through this proxy at this moment.
    Trusted { proxy: Proxy, at: i64 },
    /// Bottleship found the proxy can't tell home from outside.
    Distrusted {
        proxy: Proxy,
        at: i64,
        why: Distrust,
        /// The address Bottleship saw.
        seen: String,
    },
}

/// Why trust was withdrawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distrust {
    /// The outside check, from a phone on mobile data, arrived with a home
    /// address.
    OutsideLookedHome,
    /// The proxy reported its own address as the visitor's.
    ProxyReportedItself,
}

impl Distrust {
    fn key(self) -> &'static str {
        match self {
            Self::OutsideLookedHome => "outside_looked_home",
            Self::ProxyReportedItself => "proxy_reported_itself",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        [Self::OutsideLookedHome, Self::ProxyReportedItself]
            .into_iter()
            .find(|why| why.key() == key)
    }
}

impl HomeTrust {
    /// Whether home addresses reported by `proxy` may be believed.
    pub fn trusts(&self, proxy: Proxy) -> bool {
        matches!(self, Self::Trusted { proxy: checked, .. } if *checked == proxy)
    }

    /// How it is stored: `trusted:caddy:1794572230` or
    /// `distrusted:caddy:1794572230:outside_looked_home:192.168.1.1` (the
    /// address last, as an IPv6 one holds colons).
    pub fn to_stored(&self) -> String {
        match self {
            Self::NotChecked => String::new(),
            Self::Trusted { proxy, at } => format!("trusted:{}:{at}", proxy.key()),
            Self::Distrusted {
                proxy,
                at,
                why,
                seen,
            } => format!("distrusted:{}:{at}:{}:{seen}", proxy.key(), why.key()),
        }
    }

    /// Anything unreadable reads as not checked (which trusts nothing).
    pub fn from_stored(stored: &str) -> Self {
        let mut parts = stored.splitn(5, ':');
        let kind = parts.next();
        let proxy = parts.next().and_then(Proxy::from_key);
        let at = parts.next().and_then(|at| at.parse().ok());
        match (kind, proxy, at) {
            (Some("trusted"), Some(proxy), Some(at)) => Self::Trusted { proxy, at },
            (Some("distrusted"), Some(proxy), Some(at)) => {
                match (parts.next().and_then(Distrust::from_key), parts.next()) {
                    (Some(why), Some(seen)) => Self::Distrusted {
                        proxy,
                        at,
                        why,
                        seen: seen.to_string(),
                    },
                    _ => Self::NotChecked,
                }
            }
            _ => Self::NotChecked,
        }
    }
}

/// A visit through the proxy, for the Caddy page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenVisit {
    pub visitor: IpAddr,
    pub proxy: Proxy,
    pub at: i64,
    /// The address is a home one (believed or not).
    pub home_address: bool,
    /// It looks like a router or a container network's gateway, not a
    /// visitor (see [`looks_like_a_gateway`]).
    pub looks_like_gateway: bool,
}

/// The visitor's address is the proxy's own: the proxy is reporting itself.
pub fn proxy_reported_itself(visitor: IpAddr, peer: IpAddr) -> bool {
    let (visitor, peer) = (visitor.to_canonical(), peer.to_canonical());
    visitor == peer && !visitor.is_loopback()
}

/// The visitor's address looks like the gateway of the proxy's own network
/// (`172.17.0.1` next to a proxy at `172.17.0.2`; `192.168.1.1` next to
/// `192.168.1.50`): a container network or a router that rewrites
/// forwarded traffic. Real visitors at home have other addresses, but a
/// router that rewrites only home visitors' traffic also looks like this,
/// so it is only a warning.
pub fn looks_like_a_gateway(visitor: IpAddr, peer: IpAddr) -> bool {
    match (visitor.to_canonical(), peer.to_canonical()) {
        (IpAddr::V4(visitor), IpAddr::V4(peer)) => {
            let (v, p) = (visitor.octets(), peer.octets());
            visitor.is_private() && v[..3] == p[..3] && v[3] == 1 && visitor != peer
        }
        _ => false,
    }
}

fn fingerprint(code: &str) -> String {
    Sha256::digest(code.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What the outside check found, for the phone's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutsideVerdict {
    /// Bottleship saw an outside address: home and outside can be told apart.
    Outside(IpAddr),
    /// Bottleship saw a home address for a visit that should be from outside.
    LooksHome(IpAddr),
}

/// Recent visits, newest first, one per address.
#[derive(Debug, Default)]
pub struct RecentVisits(VecDeque<SeenVisit>);

impl RecentVisits {
    fn note(&mut self, visit: SeenVisit) {
        self.0.retain(|seen| seen.visitor != visit.visitor);
        self.0.push_front(visit);
        self.0.truncate(RECENT_VISITS);
    }
}

impl Caddy {
    /// Notes a visit that came through the proxy (online or not), for the
    /// Caddy page, and withdraws trust if the proxy reported its own
    /// address as the visitor's. `peer` is the address the proxy connected
    /// to Bottleship from.
    pub async fn note_visit(
        &self,
        arrived: &Arrival,
        peer: IpAddr,
        extra: &[Network],
        trust: &HomeTrust,
        now: i64,
    ) -> Result<(), AuthError> {
        if !arrived.via_caddy {
            return Ok(());
        }
        let visit = SeenVisit {
            visitor: arrived.visitor,
            proxy: arrived.proxy,
            at: now,
            home_address: is_home_address(arrived.visitor, extra),
            looks_like_gateway: looks_like_a_gateway(arrived.visitor, peer),
        };
        if let Ok(mut recent) = self.recent.lock() {
            recent.note(visit);
        }
        if let Ok(mut caddy_peer) = self.caddy_peer.lock() {
            *caddy_peer = Some(peer.to_canonical());
        }
        if proxy_reported_itself(arrived.visitor, peer)
            && !matches!(trust, HomeTrust::Distrusted { .. })
        {
            let found = HomeTrust::Distrusted {
                proxy: arrived.proxy,
                at: now,
                why: Distrust::ProxyReportedItself,
                seen: arrived.visitor.to_string(),
            };
            self.run(move |db| withdraw(db, &found)).await?;
        }
        Ok(())
    }

    /// The last addresses seen through the proxy, newest first.
    pub fn recent_visits(&self) -> Vec<SeenVisit> {
        self.recent
            .lock()
            .map(|recent| recent.0.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// What Bottleship believes about the proxy's home addresses.
    pub async fn home_trust(&self) -> Result<HomeTrust, AuthError> {
        self.run(|db| {
            Ok(read(db, HOME_TRUST_SETTING)?
                .map(|stored| HomeTrust::from_stored(&stored))
                .unwrap_or_default())
        })
        .await
    }

    /// Makes a one-time link for the outside check, good for
    /// [`OUTSIDE_CHECK_SECONDS`]. A newer link replaces an older one. `None`
    /// if the computer's random number source isn't available.
    pub async fn start_outside_check(
        &self,
        _who: &TwoStepAdminSession,
        now: i64,
    ) -> Result<Option<String>, AuthError> {
        let Some(code) = new_key() else {
            return Ok(None);
        };
        let stored = format!("{}:{}", fingerprint(&code), now + OUTSIDE_CHECK_SECONDS);
        self.run(move |db| write(db, OUTSIDE_CHECK_SETTING, &stored))
            .await?;
        Ok(Some(code))
    }

    /// The phone opened the outside-check link. `None` if the link is
    /// wrong, used or out of date, or the visit didn't come through the
    /// proxy. Otherwise records and returns what Bottleship saw.
    pub async fn finish_outside_check(
        &self,
        code: String,
        arrived: Arrival,
        extra: Vec<Network>,
        now: i64,
    ) -> Result<Option<OutsideVerdict>, AuthError> {
        if !arrived.via_caddy {
            return Ok(None);
        }
        self.run(move |db| {
            let Some(stored) = read(db, OUTSIDE_CHECK_SETTING)? else {
                return Ok(None);
            };
            let Some((hash, expires)) = stored.split_once(':') else {
                return Ok(None);
            };
            let good: bool =
                subtle::ConstantTimeEq::ct_eq(hash.as_bytes(), fingerprint(&code).as_bytes())
                    .into();
            if !good {
                return Ok(None);
            }
            // Used up, whatever it finds.
            write(db, OUTSIDE_CHECK_SETTING, "")?;
            if expires
                .parse::<i64>()
                .map_or(true, |expires| expires <= now)
            {
                return Ok(None);
            }
            let visitor = arrived.visitor;
            if is_home_address(visitor, &extra) {
                let found = HomeTrust::Distrusted {
                    proxy: arrived.proxy,
                    at: now,
                    why: Distrust::OutsideLookedHome,
                    seen: visitor.to_string(),
                };
                withdraw(db, &found)?;
                Ok(Some(OutsideVerdict::LooksHome(visitor)))
            } else {
                let found = HomeTrust::Trusted {
                    proxy: arrived.proxy,
                    at: now,
                };
                write(db, HOME_TRUST_SETTING, &found.to_stored())?;
                Ok(Some(OutsideVerdict::Outside(visitor)))
            }
        })
        .await
    }

    /// Forget the result of the outside check (after changing the proxy or
    /// the network). Also switches "admin pages from home only" off.
    pub async fn forget_home_trust(
        &self,
        who: &TwoStepAdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            write(db, HOME_TRUST_SETTING, "")?;
            if read(db, ADMIN_HOME_ONLY_SETTING)?.as_deref() == Some("1") {
                write(db, ADMIN_HOME_ONLY_SETTING, "0")?;
            }
            record_admin_change(
                db,
                now,
                &who,
                Event::SettingChanged,
                HOME_TRUST_SETTING,
                Some(("checked", "not checked")),
                from,
            )
        })
        .await
    }
}

/// Records that home addresses can't be believed, and switches "admin
/// pages from home only" off (it could only lock the admins out now).
fn withdraw(db: &rusqlite::Connection, found: &HomeTrust) -> rusqlite::Result<()> {
    write(db, HOME_TRUST_SETTING, &found.to_stored())?;
    if read(db, ADMIN_HOME_ONLY_SETTING)?.as_deref() == Some("1") {
        write(db, ADMIN_HOME_ONLY_SETTING, "0")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap_or(IpAddr::from([0, 0, 0, 0]))
    }

    #[test]
    fn trust_survives_being_stored_and_names_its_proxy() {
        for trust in [
            HomeTrust::NotChecked,
            HomeTrust::Trusted {
                proxy: Proxy::Caddy,
                at: 1_794_572_230,
            },
            HomeTrust::Distrusted {
                proxy: Proxy::Traefik,
                at: 5,
                why: Distrust::OutsideLookedHome,
                seen: "fd00::1:2".into(),
            },
        ] {
            assert_eq!(HomeTrust::from_stored(&trust.to_stored()), trust);
        }
        assert_eq!(
            HomeTrust::from_stored("trusted:martian:5"),
            HomeTrust::NotChecked
        );
        let caddy = HomeTrust::Trusted {
            proxy: Proxy::Caddy,
            at: 1,
        };
        assert!(caddy.trusts(Proxy::Caddy));
        // A different proxy hasn't been checked.
        assert!(!caddy.trusts(Proxy::Nginx));
        assert!(!HomeTrust::NotChecked.trusts(Proxy::Caddy));
    }

    #[test]
    fn a_proxy_reporting_itself_or_a_gateway_is_noticed() {
        assert!(proxy_reported_itself(ip("172.18.0.3"), ip("172.18.0.3")));
        assert!(proxy_reported_itself(
            ip("::ffff:172.18.0.3"),
            ip("172.18.0.3")
        ));
        // Caddy and Bottleship on one machine, a visitor elsewhere: fine.
        assert!(!proxy_reported_itself(ip("192.168.1.20"), ip("127.0.0.1")));
        // Someone browsing on the server itself.
        assert!(!proxy_reported_itself(ip("127.0.0.1"), ip("127.0.0.1")));

        assert!(looks_like_a_gateway(ip("172.17.0.1"), ip("172.17.0.2")));
        assert!(looks_like_a_gateway(ip("192.168.1.1"), ip("192.168.1.50")));
        assert!(!looks_like_a_gateway(
            ip("192.168.1.20"),
            ip("192.168.1.50")
        ));
        assert!(!looks_like_a_gateway(ip("203.0.113.1"), ip("203.0.113.9")));
        assert!(!looks_like_a_gateway(
            ip("192.168.104.1"),
            ip("192.168.1.50")
        ));
    }
}

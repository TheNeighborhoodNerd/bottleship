//! Notices that the Cloudflare tunnel arrives from another address than the
//! one Caddy trusts (`cloudflared` got a new one, say). Every visitor then
//! shares one address again, and one person's wrong passwords lock out
//! everyone. An admin hears of it once for each new address.
//!
//! The hint costs nothing: visits from Cloudflare that arrive with a home
//! address are counted already ([`Caddy::note_tunnel_visit`]). Anyone at home
//! can send Caddy such a visit, so one look from outside
//! ([`super::outside`]) settles it before anything is said.

use std::net::IpAddr;

use super::outside::Outcome;
use super::{Caddy, DOMAIN_SETTING, TUNNEL_SETTING, read, write};
use crate::auth::AuthError;
use crate::events::{EventKind, record};

/// The address an admin was told of; empty while all is well.
const TOLD_SETTING: &str = "caddy_tunnel_told";
/// A counted visit is a hint this long.
const RECENT: i64 = 2 * 60;
/// Between looks while all may be well again, or while a hint proves wrong.
const LOOK_AGAIN: i64 = 10 * 60;

struct Now {
    domain: String,
    trusted: String,
    told: String,
}

/// Whether a look from outside is worth it. `hint`: the last counted visit's
/// address and time.
fn look(now: &Now, hint: Option<(IpAddr, i64)>, last_look: i64, at: i64) -> bool {
    let recent = hint.filter(|(_, last)| at - last < RECENT);
    match recent {
        // The very address an admin knows of: nothing new.
        Some((address, _)) if address.to_string() == now.told => false,
        _ if at - last_look < LOOK_AGAIN => false,
        Some(_) => true,
        // Told, and no such visit since: put right, or nobody came.
        None => !now.told.is_empty(),
    }
}

/// What the look says: `Some` is what to keep as told, and whether to tell.
fn settled(now: &Now, outcome: &Outcome, counted: Option<IpAddr>) -> Option<(String, bool)> {
    let Outcome::Arrived {
        visitor,
        through_cloudflare: true,
        ..
    } = outcome
    else {
        // It says nothing about the tunnel's address.
        return None;
    };
    // The look itself is counted when it arrives with a home address.
    if counted != Some(*visitor) {
        return (!now.told.is_empty()).then(|| (String::new(), false));
    }
    let address = visitor.to_string();
    (address != now.told).then_some((address, true))
}

/// The alert's words: at most 200 characters are kept.
fn words(address: &str, trusted: &str, shared: bool) -> String {
    let what = format!(
        "The tunnel now arrives from {address}, not {trusted}: all visitors share one address. "
    );
    let todo = if shared {
        "That one can't be trusted: give cloudflared its own (Settings, Cloudflare, Go online, step 2)."
    } else {
        "Press Trust this address (Settings, Cloudflare, Go online, step 5)."
    };
    what + todo
}

impl Caddy {
    /// Called once a minute.
    pub(super) async fn watch_tunnel(&self, last_look: &mut i64, at: i64) -> Result<(), AuthError> {
        let now = self
            .run(|db| {
                // With Traefik in front, the address Caddy trusts says nothing.
                let online = read(db, "exposure")?.as_deref() == Some("online")
                    && read(db, crate::traefik::apply::ON)?.is_none();
                let told = read(db, TOLD_SETTING)?.unwrap_or_default();
                match (online, read(db, DOMAIN_SETTING)?, read(db, TUNNEL_SETTING)?) {
                    (true, Some(domain), Some(trusted)) => Ok(Some(Now {
                        domain,
                        trusted,
                        told,
                    })),
                    // Not in use, so nothing to be told of; new when it is.
                    _ => {
                        if !told.is_empty() {
                            write(db, TOLD_SETTING, "")?;
                        }
                        Ok(None)
                    }
                }
            })
            .await?;
        let Some(now) = now else {
            return Ok(());
        };
        if !look(&now, self.last_tunnel_visit(), *last_look, at) {
            return Ok(());
        }
        *last_look = at;
        let seen = self.look_from_outside(&now.domain, at).await;
        let counted = self
            .last_tunnel_visit()
            .filter(|(_, last)| *last >= at)
            .map(|(address, _)| address);
        let Some((told, tell)) = settled(&now, &seen.outcome, counted) else {
            return Ok(());
        };
        let shared = matches!(seen.outcome, Outcome::Arrived { shared: true, .. });
        self.run(move |db| {
            // Put right while this looked: then it is not so any more.
            if read(db, TUNNEL_SETTING)?.as_deref() != Some(now.trusted.as_str()) {
                return Ok(());
            }
            if tell {
                let words = words(&told, &now.trusted, shared);
                record(db, EventKind::CloudflareProblem, &words, at)?;
            }
            write(db, TOLD_SETTING, &told)
        })
        .await
    }

    /// Whether others at home can arrive with this address too, as far as
    /// Bottleship has seen Caddy ([`super::home_trust::is_shared_address`]).
    pub fn tunnel_address_shared(&self, address: IpAddr) -> bool {
        let caddy = self.seen_at.lock().ok().and_then(|seen| *seen);
        // Not seen yet: only what an address says by itself.
        let caddy = caddy.unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        super::home_trust::is_shared_address(address, caddy)
    }

    /// Where Caddy connects from.
    pub fn note_caddy_at(&self, peer: IpAddr) {
        if let Ok(mut seen) = self.seen_at.lock() {
            *seen = Some(peer.to_canonical());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const AT: i64 = 1_798_029_600;

    fn now(told: &str) -> Now {
        Now {
            domain: "example.com".into(),
            trusted: "10.89.0.7".into(),
            told: told.into(),
        }
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn arrived(visitor: &str) -> Outcome {
        Outcome::Arrived {
            visitor: ip(visitor),
            through_cloudflare: true,
            shared: false,
            status: 200,
        }
    }

    #[test]
    fn it_looks_only_when_there_is_something_to_find_out() {
        let hint = |seconds: i64| Some((ip("10.89.0.9"), AT - seconds));
        assert!(!look(&now(""), None, 0, AT), "all is well, and quiet");
        assert!(look(&now(""), hint(30), 0, AT));
        assert!(!look(&now(""), hint(600), 0, AT), "long ago");
        assert!(!look(&now(""), hint(30), AT - 60, AT), "just looked");
        // Told already: not again while it lasts, but again for another one.
        assert!(!look(&now("10.89.0.9"), hint(30), 0, AT));
        assert!(look(&now("10.89.0.8"), hint(30), 0, AT));
        // Told, and quiet since: it may be right again.
        assert!(look(&now("10.89.0.9"), hint(600), 0, AT));
    }

    #[test]
    fn one_alert_for_each_new_address() {
        let new = arrived("10.89.0.9");
        let counted = Some(ip("10.89.0.9"));
        assert_eq!(
            settled(&now(""), &new, counted),
            Some(("10.89.0.9".into(), true))
        );
        assert_eq!(settled(&now("10.89.0.9"), &new, counted), None);
        assert_eq!(
            settled(&now("10.89.0.8"), &new, counted),
            Some(("10.89.0.9".into(), true))
        );
        // Right again: the next one is new, even at the same address.
        let right = arrived("203.0.113.5");
        assert_eq!(settled(&now(""), &right, None), None);
        assert_eq!(
            settled(&now("10.89.0.9"), &right, None),
            Some((String::new(), false))
        );
        // Somebody at home sent Caddy the hint: the look came in right.
        assert_eq!(settled(&now(""), &right, counted), None);
        // No answer says nothing.
        assert_eq!(settled(&now("10.89.0.9"), &Outcome::NoName, None), None);
    }

    #[test]
    fn the_alert_says_what_to_press() {
        let can = words("10.89.0.9", "10.89.0.7", false);
        assert!(can.contains(crate::cloudflare::words::APART_TRUST), "{can}");
        assert!(can.contains("10.89.0.9") && can.contains("10.89.0.7"));
        let long = "192.168.100.100";
        for shared in [false, true] {
            let words = words(long, long, shared);
            assert!(words.chars().count() <= 200, "{words}");
        }
    }
}

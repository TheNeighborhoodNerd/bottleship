//! One look at Bottleship's own address the way a visitor on the internet
//! sees it (#632): the name is asked of a public name server, not of the home
//! network's own (which may point it straight at Caddy), and the visit then
//! goes through Cloudflare, the tunnel and Caddy back to Bottleship. It
//! carries a one-time marker, so [`Caddy::outside_arrived`] knows it for what
//! it is, and says which address Caddy gave it.
//!
//! This is what the steps of "Go online with Cloudflare" are ticked from.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::Caddy;
use super::self_test::{MARKER_HEADER, https_get};
use crate::fetch::{self, AppAddress, Request};

/// How long a good look counts before Bottleship looks again, and any other.
const GOOD_SECONDS: i64 = 60;
const OTHER_SECONDS: i64 = 6;
/// How long a page waits for a look before it is drawn without one.
const PAGE_WAIT: Duration = Duration::from_secs(4);

/// How the look went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It came back to Bottleship through Caddy.
    Arrived {
        /// The visitor's address, as Caddy gave it.
        visitor: IpAddr,
        /// It carried what Cloudflare adds to every visit.
        through_cloudflare: bool,
        /// The address isn't the visitor's or the tunnel's alone (see
        /// [`super::home_trust::is_shared_address`]).
        shared: bool,
        /// What was answered.
        status: u16,
    },
    /// Somebody answered, but the visit never reached Bottleship.
    NeverArrived(u16),
    /// The public name server doesn't know the name (yet).
    NoName,
    /// No answer, with the reason.
    NoAnswer(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub domain: String,
    pub at: i64,
    pub outcome: Outcome,
}

/// The look under way, and the last one.
#[derive(Debug, Default)]
pub struct Outside {
    marker: Option<String>,
    arrived: Option<(IpAddr, bool, bool)>,
    last: Option<Seen>,
}

/// Kept in [`Caddy`], in memory only.
#[derive(Debug, Clone, Default)]
pub struct Looking {
    state: Arc<Mutex<Outside>>,
    /// One look at a time.
    one: Arc<tokio::sync::Mutex<()>>,
}

impl Caddy {
    /// Whether a request is the look under way.
    pub fn is_outside_look(&self, headers: &axum::http::HeaderMap) -> bool {
        let Some(sent) = crate::net::only_one(headers, MARKER_HEADER) else {
            return false;
        };
        self.outside.state.lock().ok().is_some_and(|state| {
            state.marker.as_deref().is_some_and(|marker| {
                subtle::ConstantTimeEq::ct_eq(sent.as_bytes(), marker.as_bytes()).into()
            })
        })
    }

    /// The look came back through Caddy, which connected from `peer`.
    pub fn outside_arrived(&self, visitor: IpAddr, peer: IpAddr, through_cloudflare: bool) {
        let shared = super::home_trust::is_shared_address(visitor, peer);
        if let Ok(mut state) = self.outside.state.lock() {
            state.arrived = Some((visitor.to_canonical(), through_cloudflare, shared));
        }
    }

    /// Something changed that a look depends on: the last one says nothing.
    pub fn forget_outside_look(&self) {
        if let Ok(mut state) = self.outside.state.lock() {
            state.last = None;
        }
    }

    /// The last look at `domain`, or a new one when that is too old. A page
    /// waits a few seconds for it and is then drawn without (`None`); the
    /// look goes on, and the next page has it.
    pub async fn seen_from_outside(&self, domain: &str, now: i64) -> Option<Seen> {
        let fresh = |seen: &Seen| {
            let kept = match seen.outcome {
                Outcome::Arrived { .. } => GOOD_SECONDS,
                _ => OTHER_SECONDS,
            };
            seen.domain == domain && now - seen.at < kept
        };
        let last = self.last_look();
        if last.as_ref().is_some_and(fresh) {
            return last;
        }
        let caddy = self.clone();
        let name = domain.to_string();
        let looking = tokio::spawn(async move { caddy.look_from_outside(&name, now).await });
        match tokio::time::timeout(PAGE_WAIT, looking).await {
            Ok(Ok(seen)) => Some(seen),
            // Still looking: what was seen last, if it was this address.
            _ => last.filter(|seen| seen.domain == domain),
        }
    }

    fn last_look(&self) -> Option<Seen> {
        self.outside
            .state
            .lock()
            .ok()
            .and_then(|state| state.last.clone())
    }

    /// Looks now, however long it takes.
    pub async fn look_from_outside(&self, domain: &str, now: i64) -> Seen {
        let _one_at_a_time = self.outside.one.lock().await;
        // Another page's look may have ended while this one waited.
        if let Some(seen) = self.last_look()
            && seen.domain == domain
            && seen.at >= now
        {
            return seen;
        }
        let outcome = self.ask_from_outside(domain).await;
        let seen = Seen {
            domain: domain.to_string(),
            at: now,
            outcome,
        };
        if let Ok(mut state) = self.outside.state.lock() {
            state.marker = None;
            state.last = Some(seen.clone());
        }
        seen
    }

    async fn ask_from_outside(&self, domain: &str) -> Outcome {
        let Some(marker) = super::new_key() else {
            return Outcome::NoAnswer("no random numbers".to_string());
        };
        if let Ok(mut state) = self.outside.state.lock() {
            state.marker = Some(marker.clone());
            state.arrived = None;
        }
        let asked = https_get(domain, "/", &[(MARKER_HEADER, &marker)], true).await;
        let arrived = self
            .outside
            .state
            .lock()
            .ok()
            .and_then(|mut state| state.arrived.take());
        match (asked, arrived) {
            (Ok(answer), Some((visitor, through_cloudflare, shared))) => Outcome::Arrived {
                visitor,
                through_cloudflare,
                shared,
                status: answer.status,
            },
            (Ok(answer), None) => Outcome::NeverArrived(answer.status),
            (Err(reason), _) if reason == NO_NAME => Outcome::NoName,
            (Err(reason), _) => Outcome::NoAnswer(reason),
        }
    }
}

const NO_NAME: &str = "no public address";

/// The name's addresses as the internet knows them, asked of Cloudflare's
/// public name server by its number, so the home network's own name server
/// has no say.
pub(super) async fn public_places(host: &str) -> Result<Vec<std::net::SocketAddr>, String> {
    let server = AppAddress::parse_connection("https://1.1.1.1").ok_or("odd address")?;
    let path = [
        "/dns-query?type=A&name=",
        &crate::web::form::percent_encode(host),
    ]
    .concat();
    let answer = fetch::send(
        &server,
        &Request {
            method: "GET",
            path: &path,
            headers: &[("Accept", "application/dns-json")],
            json: None,
            form: None,
        },
    )
    .await
    .map_err(|error| error.to_string())?;
    let found = addresses(&answer.body);
    if found.is_empty() {
        return Err(NO_NAME.to_string());
    }
    Ok(found
        .into_iter()
        .map(|address| std::net::SocketAddr::new(IpAddr::V4(address), 443))
        .collect())
}

/// The addresses in a name server's JSON answer, only those on the internet.
fn addresses(body: &str) -> Vec<std::net::Ipv4Addr> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    json.get("Answer")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|one| one.get("data")?.as_str()?.parse().ok())
        .filter(|address| crate::cloudflare::public_v4(*address))
        .take(4)
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn only_addresses_on_the_internet_are_taken_from_the_name_server() {
        let body = r#"{"Status":0,"Answer":[
            {"name":"example.com","type":5,"data":"other.example.net."},
            {"name":"example.com","type":1,"data":"104.16.132.229"},
            {"name":"example.com","type":1,"data":"192.168.1.10"},
            {"name":"example.com","type":1,"data":"127.0.0.1"}]}"#;
        assert_eq!(
            addresses(body),
            vec!["104.16.132.229".parse::<std::net::Ipv4Addr>().unwrap()]
        );
        assert!(addresses(r#"{"Status":3}"#).is_empty());
        assert!(addresses("not json").is_empty());
    }
}

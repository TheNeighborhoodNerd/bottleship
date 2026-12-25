//! Events out to programs (step 35, `f112`).
//!
//! A program's token with `hear_events` for a kind, and an address, is sent
//! each event of that kind as JSON:
//!
//! ```json
//! {"event": "app_down", "subject": "Sonarr", "at": 1794985200}
//! ```
//!
//! with `X-Bottleship-Event: app_down` and
//! `X-Bottleship-Signature: sha256=<hex HMAC-SHA256 of the body>`, keyed with
//! the secret shown when the token was made. Three tries, waiting longer each
//! time, then dropped; the token's row on Settings → Tokens says how the last
//! one went. Only the event's own subject goes out.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};

use crate::auth::{AuthError, GitSealer};
use crate::capabilities::{Capability, Holder};
use crate::db::Db;
use crate::events::{Event, Events};
use crate::fetch::{self, AppAddress, Request};

/// Waits between tries.
const RETRY_WAITS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];

/// Events waiting for one program; past this the newest is dropped.
const QUEUE: usize = 32;

/// The JSON sent for an event. `id` is new for each event (the same on
/// every try), so a program can ignore one it already has.
pub fn payload(event: &Event, id: &str) -> String {
    serde_json::json!({
        "id": id,
        "event": event.kind.key(),
        "subject": event.subject,
        "at": event.at,
    })
    .to_string()
}

fn new_id() -> String {
    crate::auth::random_bytes::<16>()
        .map(|bytes| crate::auth::hex(&bytes))
        .unwrap_or_default()
}

/// The signature header's value for a body.
pub fn signature(secret: &str, body: &str) -> Option<String> {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(body.as_bytes());
    Some(["sha256=", &crate::auth::hex(&mac.finalize().into_bytes())].concat())
}

/// Splits a program's address into where to connect and the path to ask.
pub fn split_url(url: &str) -> Option<(AppAddress, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let (host, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    let address = AppAddress::parse_connection(&[scheme, "://", host].concat())?;
    Some((address, path.to_string()))
}

/// Sends one event to one program, with retries while its token still hears
/// it. Gives a short result.
async fn send(db: &Db, token: i64, url: &str, secret: &str, event: &Event) -> String {
    let Some((address, path)) = split_url(url) else {
        return "address refused".to_string();
    };
    let body = payload(event, &new_id());
    let Some(signed) = signature(secret, &body) else {
        return "could not sign".to_string();
    };
    let headers = [
        ("X-Bottleship-Event", event.kind.key()),
        ("X-Bottleship-Signature", signed.as_str()),
    ];
    let mut last = String::new();
    for attempt in 0..=RETRY_WAITS.len() {
        let request = Request {
            method: "POST",
            path: &path,
            headers: &headers,
            json: Some(&body),
            form: None,
        };
        match fetch::send(&address, &request).await {
            Ok(answer) if (200..300).contains(&answer.status) => {
                return format!("delivered ({})", answer.status);
            }
            Ok(answer) => last = format!("answered {}", answer.status),
            Err(error) => last = error.to_string(),
        }
        if let Some(wait) = RETRY_WAITS.get(attempt) {
            tokio::time::sleep(*wait).await;
            // Revoked meanwhile: no more tries.
            if !still_hears(db, token, event).await {
                return "stopped: the token no longer hears this".to_string();
            }
        }
    }
    ["not delivered: ", last.as_str()].concat()
}

/// The programs to send an event to: their token, address and secret.
async fn listeners_for(
    db: &Db,
    sealer: &GitSealer,
    event: &Event,
    now: i64,
) -> Result<Vec<(i64, String, String)>, AuthError> {
    // Suricata's alerts never go to a program (step 50b), whatever it was
    // granted.
    if event.kind.is_admins_only() {
        return Ok(Vec::new());
    }
    let kind = event.kind.grant_key().to_string();
    let rows = db
        .read(move |db| {
            let mut found = Vec::new();
            for (id, url, sealed) in crate::tokens::listeners(db, now)? {
                if crate::capabilities::allowed(
                    db,
                    &Holder::Token(id),
                    Capability::HearEvents,
                    &kind,
                )? {
                    found.push((id, url, sealed));
                }
            }
            Ok(found)
        })
        .await
        .map_err(AuthError::Db)?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, url, sealed)| {
            let secret = sealer.open(id, crate::tokens::EVENTS_SECRET, &sealed)?;
            Some((id, url, secret))
        })
        .collect())
}

/// Whether a token still hears this kind of event now.
async fn still_hears(db: &Db, token: i64, event: &Event) -> bool {
    if event.kind.is_admins_only() {
        return false;
    }
    let kind = event.kind.grant_key().to_string();
    let now = jiff::Timestamp::now().as_second();
    db.read(move |db| {
        let listening = crate::tokens::listeners(db, now)?
            .iter()
            .any(|(id, _, _)| *id == token);
        Ok(listening
            && crate::capabilities::allowed(
                db,
                &Holder::Token(token),
                Capability::HearEvents,
                &kind,
            )?)
    })
    .await
    .unwrap_or(false)
}

/// One event for one program's worker, with where to send it.
struct Delivery {
    event: Event,
    url: String,
    secret: String,
}

/// A program's worker: sends its events one at a time, in order.
async fn worker(db: Db, token: i64, mut queue: tokio::sync::mpsc::Receiver<Delivery>) {
    while let Some(delivery) = queue.recv().await {
        let result = send(&db, token, &delivery.url, &delivery.secret, &delivery.event).await;
        let at = jiff::Timestamp::now().as_second();
        let _ = db
            .call(move |db| crate::tokens::note_event(db, token, &result, at))
            .await;
    }
}

/// Sends events to programs, for as long as Bottleship runs. Each program
/// has its own worker and queue, so a slow one holds up nobody else and its
/// events arrive in order.
pub async fn keep_sending(events: Events, db: Db, sealer: GitSealer) {
    use std::collections::HashMap;
    use tokio::sync::mpsc;
    let mut heard = events.subscribe_all();
    let mut workers: HashMap<i64, mpsc::Sender<Delivery>> = HashMap::new();
    loop {
        let event = match heard.recv().await {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        let now = jiff::Timestamp::now().as_second();
        let listeners = match listeners_for(&db, &sealer, &event, now).await {
            Ok(listeners) => listeners,
            Err(error) => {
                eprintln!("Bottleship could not find the programs to send an event to: {error}");
                continue;
            }
        };
        workers.retain(|_, sender| !sender.is_closed());
        for (id, url, secret) in listeners {
            let sender = workers.entry(id).or_insert_with(|| {
                let (sender, receiver) = mpsc::channel(QUEUE);
                tokio::spawn(worker(db.clone(), id, receiver));
                sender
            });
            let delivery = Delivery {
                event: event.clone(),
                url,
                secret,
            };
            if sender.try_send(delivery).is_err() {
                let at = jiff::Timestamp::now().as_second();
                let _ = db
                    .call(move |db| {
                        crate::tokens::note_event(db, id, "dropped: too many events waiting", at)
                    })
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::events::EventKind;

    #[test]
    fn an_event_is_sent_as_signed_json() {
        let event = Event {
            kind: EventKind::AppDown,
            subject: "Sonarr".into(),
            at: 1_794_985_200,
            address: None,
            urgent: false,
        };
        let body = payload(&event, "abc");
        assert_eq!(
            body,
            r#"{"at":1794985200,"event":"app_down","id":"abc","subject":"Sonarr"}"#
        );
        let signed = signature("s3cret", &body).unwrap();
        assert!(signed.starts_with("sha256=") && signed.len() == 7 + 64);
        assert_ne!(signed, signature("other", &body).unwrap());
    }

    #[test]
    fn a_programs_address_is_split_into_host_and_path() {
        let (address, path) = split_url("https://tablet.lan:8080/bottleship/events").unwrap();
        assert_eq!((address.host.as_str(), address.port), ("tablet.lan", 8080));
        assert_eq!(path, "/bottleship/events");
        assert_eq!(split_url("http://tablet.lan").unwrap().1, "/");
        assert!(split_url("ftp://x/y").is_none());
    }
}

//! The engine's events (C5 Task 11): from `after_ns` to now, only the
//! kinds asked for, with nothing from an event but its kind, action, time,
//! name and image.

use std::collections::HashMap;
use std::time::Duration;

use bollard::Docker;
use bollard::models::EventMessage;
use bollard::query_parameters::EventsOptions;
use futures_util::StreamExt;
use ghostship_proto::events::{EngineEvent, EventKind, EventsRequest, after, clean};

/// Most events read before cutting (the answer keeps the newest).
const MAX_READ: usize = 5000;

/// One event as sent; `None` for one without a time.
pub fn from_message(message: &EventMessage) -> Option<EngineEvent> {
    let at_ns = message.time_nano.or_else(|| {
        message
            .time
            .map(|seconds| seconds.saturating_mul(1_000_000_000))
    })?;
    let kind = EventKind::from_word(&message.typ.map(|typ| typ.to_string()).unwrap_or_default());
    let attributes = message
        .actor
        .as_ref()
        .and_then(|actor| actor.attributes.clone())
        .unwrap_or_default();
    let id: String = message
        .actor
        .as_ref()
        .and_then(|actor| actor.id.clone())
        .unwrap_or_default()
        .chars()
        .take(12)
        .collect();
    Some(EngineEvent {
        at_ns,
        kind,
        action: message.action.clone().unwrap_or_default(),
        name: attributes.get("name").cloned().unwrap_or(id),
        image: if kind == EventKind::Container {
            attributes.get("image").cloned().unwrap_or_default()
        } else {
            String::new()
        },
    })
}

/// The filter for the engine.
pub fn filters(kinds: &[EventKind]) -> HashMap<String, Vec<String>> {
    let wanted: Vec<String> = if kinds.is_empty() {
        EventKind::SHOWN
            .iter()
            .map(|kind| kind.word().to_string())
            .collect()
    } else {
        kinds
            .iter()
            .filter(|kind| **kind != EventKind::Other)
            .map(|kind| kind.word().to_string())
            .collect()
    };
    HashMap::from([("type".to_string(), wanted)])
}

pub async fn read(
    docker: &Docker,
    asked: &EventsRequest,
) -> Result<(Vec<EngineEvent>, bool), String> {
    let now_s = jiff::Timestamp::now().as_second();
    let after_ns = after(asked.after_ns, now_s);
    let since = format!(
        "{}.{:09}",
        after_ns.div_euclid(1_000_000_000),
        after_ns.rem_euclid(1_000_000_000)
    );
    let options = EventsOptions {
        since: Some(since),
        until: Some(now_s.to_string()),
        filters: Some(filters(&asked.kinds)),
    };
    let mut stream = docker.events(Some(options));
    let mut found = Vec::new();
    let mut more = false;
    let reading = async {
        while let Some(message) = stream.next().await {
            let message =
                message.map_err(|error| format!("can't read the engine's events: {error}"))?;
            if let Some(event) = from_message(&message).filter(|event| event.at_ns > after_ns) {
                if found.len() >= MAX_READ {
                    more = true;
                    found.remove(0);
                }
                found.push(event);
            }
        }
        Ok::<(), String>(())
    };
    // The stream ends at `until`; an engine that keeps it open is cut off.
    if let Ok(read) = tokio::time::timeout(Duration::from_secs(10), reading).await {
        read?;
    }
    let (kept, cut) = clean(&found);
    Ok((kept, cut || more))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bollard::models::{EventActor, EventMessageTypeEnum};

    #[test]
    fn only_the_name_and_image_travel() {
        let message = EventMessage {
            typ: Some(EventMessageTypeEnum::CONTAINER),
            action: Some("start".into()),
            actor: Some(EventActor {
                id: Some("0123456789abcdef".into()),
                attributes: Some(HashMap::from([
                    ("name".to_string(), "web".to_string()),
                    ("image".to_string(), "nginx:1".to_string()),
                    (
                        "com.example.password".to_string(),
                        ["hun", "ter", "-two"].concat(),
                    ),
                ])),
            }),
            time: Some(10),
            ..EventMessage::default()
        };
        let event = from_message(&message).unwrap_or_else(|| unreachable!());
        assert_eq!(event.kind, EventKind::Container);
        assert_eq!(
            (event.name.as_str(), event.image.as_str()),
            ("web", "nginx:1")
        );
        assert_eq!(event.at_ns, 10_000_000_000);
        let sent = serde_json::to_string(&event).unwrap_or_default();
        assert!(!sent.contains(&["hun", "ter"].concat()));
    }

    #[test]
    fn no_kind_asked_means_the_four() {
        assert_eq!(filters(&[])["type"].len(), 4);
        assert_eq!(
            filters(&[EventKind::Image, EventKind::Other])["type"],
            vec!["image".to_string()]
        );
    }
}

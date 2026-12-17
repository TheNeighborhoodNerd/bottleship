//! The engine's events (C5 Task 11): what happened to containers, images,
//! volumes and networks, newest last. The page opens on the last hour and
//! then asks every few seconds for what came after (like the logs).
//! Needs `events`. Only an event's kind, action, time and the thing's name
//! and image travel: never its other attributes (labels can hold secrets).

use serde::{Deserialize, Serialize};

pub const WORD: &str = "events";
pub const FEATURE_EVENTS: &str = "events";
/// Most events in one answer (the newest kept), and the longest look back.
pub const MAX_EVENTS: usize = 300;
pub const MAX_SECONDS_BACK: i64 = 24 * 60 * 60;
/// What the page opens on.
pub const FIRST_SECONDS_BACK: i64 = 60 * 60;
const MAX_TEXT: usize = 128;
/// Bytes of events in one answer, and what JSON adds to each (field names,
/// quotes and the time). Control characters are gone by then, so only `"`
/// and `\` grow when written (see [`json_len`]).
const BUDGET: usize = crate::MAX_MESSAGE - 4096;
const EVENT_OVERHEAD: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Container,
    Image,
    Volume,
    Network,
    Other,
}

impl EventKind {
    pub const SHOWN: [EventKind; 4] = [Self::Container, Self::Image, Self::Volume, Self::Network];

    pub fn word(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Image => "image",
            Self::Volume => "volume",
            Self::Network => "network",
            Self::Other => "other",
        }
    }

    pub fn from_word(word: &str) -> Self {
        Self::SHOWN
            .into_iter()
            .find(|kind| kind.word() == word)
            .unwrap_or(Self::Other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsRequest {
    pub id: u64,
    pub at: i64,
    /// Events after this (nanoseconds since 1970).
    pub after_ns: i64,
    /// Only these kinds (none: all four).
    #[serde(default)]
    pub kinds: Vec<EventKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineEvent {
    pub at_ns: i64,
    pub kind: EventKind,
    /// `start`, `die`, `pull`, `create`, ...
    pub action: String,
    /// The container's, volume's or network's name, or the image.
    pub name: String,
    /// A container's image, when it has one.
    #[serde(default)]
    pub image: String,
}

fn short(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

/// A cleaned text's length in JSON.
fn json_len(text: &str) -> usize {
    text.len() + text.matches(['"', '\\']).count()
}

/// Cut to size and cleaned at both ends: at most [`MAX_EVENTS`], the
/// newest kept, oldest first. `true` when some were left out.
pub fn clean(events: &[EngineEvent]) -> (Vec<EngineEvent>, bool) {
    let mut kept: Vec<EngineEvent> = events
        .iter()
        .map(|event| EngineEvent {
            at_ns: event.at_ns,
            kind: event.kind,
            action: short(&event.action),
            name: short(&event.name),
            image: short(&event.image),
        })
        .collect();
    kept.sort_by_key(|event| event.at_ns);
    // The newest that fit in one message.
    let mut room = BUDGET;
    let mut first = kept.len();
    for (n, event) in kept.iter().enumerate().rev() {
        let size = json_len(&event.action)
            + json_len(&event.name)
            + json_len(&event.image)
            + EVENT_OVERHEAD;
        if kept.len() - n > MAX_EVENTS || size > room {
            break;
        }
        room -= size;
        first = n;
    }
    let cut = first > 0;
    kept.drain(..first);
    (kept, cut)
}

/// Where to start looking: never more than a day back, never ahead.
pub fn after(after_ns: i64, now_s: i64) -> i64 {
    let earliest = (now_s - MAX_SECONDS_BACK).saturating_mul(1_000_000_000);
    after_ns.clamp(earliest, now_s.saturating_mul(1_000_000_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(at_ns: i64) -> EngineEvent {
        EngineEvent {
            at_ns,
            kind: EventKind::Container,
            action: "start".into(),
            name: "web".into(),
            image: String::new(),
        }
    }

    #[test]
    fn events_page_fits_pages() {
        let many: Vec<EngineEvent> = (0..1000).rev().map(event).collect();
        let (kept, cut) = clean(&many);
        assert!(cut);
        assert_eq!(kept.len(), MAX_EVENTS);
        // The newest are kept, oldest first.
        assert_eq!(kept.first().map(|e| e.at_ns), Some(700));
        assert_eq!(kept.last().map(|e| e.at_ns), Some(999));
        let full = serde_json::to_string(&kept).unwrap_or_default();
        let long = EngineEvent {
            name: "\"".repeat(500),
            image: "i".repeat(500),
            action: "a".repeat(500),
            ..event(0)
        };
        let (worst_kept, worst_cut) = clean(&vec![long; MAX_EVENTS]);
        assert!(worst_cut);
        let worst = serde_json::to_string(&worst_kept).unwrap_or_default();
        assert!(full.len() < crate::MAX_MESSAGE);
        assert!(worst.len() + 200 < crate::MAX_MESSAGE, "{}", worst.len());
    }

    #[test]
    fn looking_back_is_limited() {
        let now = 2_000_000;
        assert_eq!(after(0, now), (now - MAX_SECONDS_BACK) * 1_000_000_000);
        assert_eq!(after(i64::MAX, now), now * 1_000_000_000);
    }
}

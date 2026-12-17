//! Archive Team Warrior (step 66): its page keeps a SockJS connection over a
//! websocket open and the Warrior says what it is doing in "frames". A read
//! listens for a moment, keeps the last of each kind, and makes one small
//! JSON answer the usual templates read.
//!
//! Limits: listens at most [`LISTEN`], reads at most [`MAX_TOTAL`] bytes in
//! all and [`MAX_FRAME`] in one frame, keeps at most [`MAX_ITEMS`] items and
//! cuts every text short. Goes through the same address check as every other
//! read ([`crate::fetch::vet`]); plain `http://` only, as the Warrior serves.

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use super::Problem;
use crate::widgets::apps::Target;

/// How long a read listens (Homarr's own 2.5 seconds).
pub const LISTEN: Duration = Duration::from_millis(2500);
/// The most bytes read in all, and the most in one frame.
const MAX_TOTAL: usize = 1 << 20;
const MAX_FRAME: usize = 256 << 10;
/// The most items kept, and the longest text kept.
const MAX_ITEMS: usize = 200;
const MAX_TEXT: usize = 300;

/// What the Warrior has said so far.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    status: Option<String>,
    runner: Option<String>,
    project: Option<String>,
    selected: Option<String>,
    broadcast: Option<String>,
    items: BTreeMap<String, String>,
    receiving: Option<f64>,
    sending: Option<f64>,
    seen_any: bool,
}

fn short(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn word(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(short)
}

impl Snapshot {
    /// Takes in one websocket text: `o` (open), `h` (heartbeat), or
    /// `a["{…}", …]`, each string being one JSON frame.
    pub fn take(&mut self, text: &str) {
        if text == "o" || text == "h" {
            self.seen_any = true;
            return;
        }
        let Some(list) = text.strip_prefix('a') else {
            return;
        };
        self.seen_any = true;
        let Ok(frames) = serde_json::from_str::<Vec<String>>(list) else {
            return;
        };
        for frame in frames {
            if let Ok(frame) = serde_json::from_str::<Value>(&frame) {
                self.apply(&frame);
            }
        }
    }

    fn set_item(&mut self, item: &Value, status: &str) {
        let Some(id) = word(item, "id") else { return };
        if self.items.len() < MAX_ITEMS || self.items.contains_key(&id) {
            self.items.insert(id, status.to_string());
        }
    }

    fn apply(&mut self, frame: &Value) {
        let Some(name) = frame.get("event_name").and_then(Value::as_str) else {
            return;
        };
        let message = frame.get("message").unwrap_or(&Value::Null);
        match name {
            "warrior.status" => self.status = word(message, "status").or(self.status.take()),
            "runner.status" => self.runner = word(message, "status").or(self.runner.take()),
            "warrior.project_selected" => self.selected = word(message, "project"),
            "warrior.broadcast_message" => self.broadcast = word(message, "message"),
            "project.refresh" => {
                if let Some(project) = message.get("project") {
                    self.project = word(project, "title");
                }
                if let Some(status) = word(message, "status") {
                    self.runner = Some(status);
                }
                if let Some(items) = message.get("items").and_then(Value::as_array) {
                    for item in items {
                        self.set_item(item, "running");
                    }
                }
            }
            "pipeline.start_item" => {
                if let Some(item) = message.get("item") {
                    self.set_item(item, "running");
                }
            }
            "item.complete" | "item.fail" | "item.cancel" => {
                let status = match name {
                    "item.complete" => "completed",
                    "item.fail" => "failed",
                    _ => "canceled",
                };
                if let Some(id) = word(message, "item_id")
                    && let Some(held) = self.items.get_mut(&id)
                {
                    *held = status.to_string();
                }
            }
            "bandwidth" => {
                self.receiving = message.get("receiving").and_then(Value::as_f64);
                self.sending = message.get("sending").and_then(Value::as_f64);
            }
            _ => {}
        }
    }

    /// The answer templates read.
    pub fn answer(&self) -> Value {
        let count = |status: &str| self.items.values().filter(|held| *held == status).count();
        let mut answer = json!({
            "status": self.status.clone().unwrap_or_else(|| "Unknown".to_string()),
            "running": count("running"),
            "completed": count("completed"),
            "failed": count("failed"),
            "canceled": count("canceled"),
        });
        let fields = answer.as_object_mut().into_iter();
        for map in fields {
            for (key, value) in [
                ("runner", self.runner.clone()),
                ("project", self.project.clone().or(self.selected.clone())),
                (
                    "broadcast",
                    self.broadcast.clone().filter(|text| !text.is_empty()),
                ),
            ] {
                if let Some(value) = value {
                    map.insert(key.to_string(), Value::from(value));
                }
            }
            for (key, value) in [("receiving", self.receiving), ("sending", self.sending)] {
                if let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) {
                    map.insert(key.to_string(), Value::from(value));
                }
            }
        }
        answer
    }
}

/// A SockJS websocket address on the Warrior: `/<time>/<session>/websocket`.
fn socket_url(target: &Target, now: i64) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.subsec_nanos())
        .unwrap_or(0);
    let host = if target.address.host.contains(':') {
        format!("[{}]", target.address.host)
    } else {
        target.address.host.clone()
    };
    format!(
        "ws://{host}:{}{}/{}/{:x}{:x}/websocket",
        target.address.port,
        target.address.base,
        now.max(0) * 1000,
        now.max(0),
        nanos
    )
}

/// Listens to the Warrior for a moment and returns what it said.
pub async fn listen(target: &Target, now: i64) -> Result<Value, Problem> {
    if target.address.secure {
        return Err(Problem::Unreachable(
            "an Archive Team Warrior is read over http://".to_string(),
        ));
    }
    let places = crate::fetch::vet(&target.address.host, target.address.port)
        .await
        .map_err(|error| Problem::Unreachable(error.to_string()))?;
    let url = socket_url(target, now);
    let deadline = tokio::time::Instant::now() + LISTEN;
    let connecting = async {
        let stream = TcpStream::connect(&places[..])
            .await
            .map_err(|error| Problem::Unreachable(error.kind().to_string()))?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME));
        tokio_tungstenite::client_async_with_config(url, stream, Some(config))
            .await
            .map_err(|_| Problem::Unreadable)
    };
    let (mut socket, _) = tokio::time::timeout_at(deadline, connecting)
        .await
        .map_err(|_| Problem::Unreachable("no answer in time".to_string()))??;
    let mut snapshot = Snapshot::default();
    let mut total = 0usize;
    while let Ok(Some(Ok(message))) = tokio::time::timeout_at(deadline, socket.next()).await {
        match message {
            Message::Text(text) => {
                total += text.as_str().len();
                if total > MAX_TOTAL {
                    break;
                }
                snapshot.take(text.as_str());
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    // Closing is courtesy; the socket is dropped either way.
    let _ = tokio::time::timeout(Duration::from_millis(200), socket.close(None)).await;
    if !snapshot.seen_any {
        return Err(Problem::Unreadable);
    }
    Ok(snapshot.answer())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    fn frames(list: &[&str]) -> String {
        format!("a{}", serde_json::to_string(list).unwrap())
    }

    #[test]
    fn frames_make_one_answer() {
        let mut snapshot = Snapshot::default();
        snapshot.take("o");
        snapshot.take(&frames(&[
            r#"{"event_name":"warrior.status","message":{"status":"Running"}}"#,
            r#"{"event_name":"project.refresh","message":{"project":{"title":"Example project"},"status":"running","items":[{"id":"a","name":"x"},{"id":"b","name":"y"}]}}"#,
            r#"{"event_name":"warrior.broadcast_message","message":{"message":"Thank you"}}"#,
        ]));
        snapshot.take(&frames(&[
            r#"{"event_name":"item.complete","message":{"item_id":"a"}}"#,
            r#"{"event_name":"pipeline.start_item","message":{"item":{"id":"c","name":"z"}}}"#,
            r#"{"event_name":"bandwidth","message":{"receiving":2048.0,"sending":512.0}}"#,
            "not json",
        ]));
        snapshot.take("h");
        snapshot.take("garbage");
        let answer = snapshot.answer();
        assert_eq!(answer["status"], "Running");
        assert_eq!(answer["project"], "Example project");
        assert_eq!(answer["broadcast"], "Thank you");
        assert_eq!(answer["running"], 2);
        assert_eq!(answer["completed"], 1);
        assert_eq!(answer["failed"], 0);
        assert_eq!(answer["receiving"], 2048.0);
    }

    #[test]
    fn nothing_said_is_unknown_and_items_are_capped() {
        let mut snapshot = Snapshot::default();
        assert_eq!(snapshot.answer()["status"], "Unknown");
        for number in 0..(MAX_ITEMS + 50) {
            snapshot.take(&frames(&[&format!(
                r#"{{"event_name":"pipeline.start_item","message":{{"item":{{"id":"i{number}","name":"n"}}}}}}"#
            )]));
        }
        assert_eq!(snapshot.answer()["running"], MAX_ITEMS);
        let long = "x".repeat(MAX_TEXT * 2);
        snapshot.take(&frames(&[&format!(
            r#"{{"event_name":"warrior.broadcast_message","message":{{"message":"{long}"}}}}"#
        )]));
        assert_eq!(
            snapshot.answer()["broadcast"].as_str().map(str::len),
            Some(MAX_TEXT)
        );
    }
}

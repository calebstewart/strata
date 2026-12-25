//! The connection to strata-core: JSON-RPC over its socket, one JSON
//! message a line (docs/protocol.md). Calls are answered in any order;
//! the subscribed state parts arrive as updates, and so do the messages of
//! the conversations subscribed to (`agent.messages.subscribe`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};

/// The parts the bridge follows.
pub const PARTS: [&str; 5] = [
    "agents",
    "agentRequests",
    "agentRemote",
    "intake",
    "projects",
];

/// The id of the `state.subscribe` call, whose result the reader turns into
/// the first [`Update::All`].
const SUBSCRIBE: u64 = 1;

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// Calls strata-core. Cheap to clone.
#[derive(Clone)]
pub struct Core {
    writer: Arc<tokio::sync::Mutex<OwnedWriteHalf>>,
    pending: Pending,
    next: Arc<AtomicU64>,
}

/// A change to the followed state.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// The whole state, by part (on subscribing, and after a lag).
    All(Map<String, Value>),
    /// One part's new value.
    Part(String, Value),
    /// A subscribed conversation so far (`agent.messages.history`): replace
    /// what was known of it.
    History(String, Vec<Value>),
    /// One new item of a subscribed conversation.
    Message(String, Value),
    /// The agent was forgotten: its subscription is over.
    Ended(String),
}

impl Core {
    /// Connects and subscribes to [`PARTS`]. The receiver gets the whole
    /// state first, then each change; it closes when strata-core goes away.
    pub async fn connect(path: &Path) -> Result<(Self, mpsc::UnboundedReceiver<Update>), String> {
        let stream = UnixStream::connect(path)
            .await
            .map_err(|e| format!("cannot connect to {}: {e}", path.display()))?;
        let (read, write) = stream.into_split();
        let core = Self {
            writer: Arc::new(tokio::sync::Mutex::new(write)),
            pending: Pending::default(),
            next: Arc::new(AtomicU64::new(SUBSCRIBE + 1)),
        };
        // Unbounded: the reader also delivers call replies, so it must never
        // wait for the bridge to drain updates while the bridge waits on a
        // reply.
        let (updates, rx) = mpsc::unbounded_channel();
        let pending = core.pending.clone();
        let mut lines = BufReader::new(read).lines();
        tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                // The subscription's snapshot, in order with the updates
                // that follow it.
                if message.get("id").and_then(Value::as_u64) == Some(SUBSCRIBE) {
                    let update = match message.get("result") {
                        Some(result) => Update::All(parts_of(result)),
                        None => break,
                    };
                    if updates.send(update).is_err() {
                        break;
                    }
                    continue;
                }
                if let Some(id) = message.get("id").and_then(Value::as_u64) {
                    let reply = match message.get("error") {
                        Some(err) => Err(err["message"].as_str().unwrap_or("error").to_owned()),
                        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    if let Some(tx) = pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(reply);
                    }
                    continue;
                }
                let params = &message["params"];
                let update = match message["method"].as_str() {
                    Some("state.update") => match params["part"].as_str() {
                        Some(part) => Update::Part(part.to_owned(), params["value"].clone()),
                        None => continue,
                    },
                    Some("state.snapshot") => Update::All(parts_of(params)),
                    Some("agent.messages.history") => Update::History(
                        params["agent"].as_str().unwrap_or("").to_owned(),
                        params["items"].as_array().cloned().unwrap_or_default(),
                    ),
                    Some("agent.message") => Update::Message(
                        params["agent"].as_str().unwrap_or("").to_owned(),
                        params["item"].clone(),
                    ),
                    Some("agent.messages.ended") => {
                        Update::Ended(params["agent"].as_str().unwrap_or("").to_owned())
                    }
                    _ => continue,
                };
                if updates.send(update).is_err() {
                    break;
                }
            }
            // Every waiting call fails with the connection.
            pending.lock().unwrap().clear();
        });
        core.send(SUBSCRIBE, "state.subscribe", json!({ "parts": PARTS }))
            .await?;
        Ok((core, rx))
    }

    /// Calls `method` and waits for its result.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(id, method, params).await?;
        rx.await
            .map_err(|_| "strata-core closed the connection".to_owned())?
    }

    async fn send(&self, id: u64, method: &str, params: Value) -> Result<(), String> {
        let mut line = serde_json::to_string(
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )
        .map_err(|e| e.to_string())?;
        line.push('\n');
        self.writer
            .lock()
            .await
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("strata-core: {e}"))
    }
}

/// The parts in a snapshot: `state.subscribe`'s result and
/// `state.snapshot`'s params are `{"seq", "state": {part: value}}`.
fn parts_of(snapshot: &Value) -> Map<String, Value> {
    snapshot
        .get("state")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_is_its_state() {
        // As `state.subscribe` returns it (docs/protocol.md).
        let snapshot =
            json!({"seq": 7, "state": {"agentRemote": {"configured": true}, "agents": []}});
        let parts = parts_of(&snapshot);
        assert_eq!(parts["agentRemote"]["configured"], true);
        assert!(parts.contains_key("agents"));
        assert!(!parts.contains_key("seq"));
        assert!(parts_of(&json!({"seq": 1})).is_empty());
    }
}

//! The state the UI draws, streamed to subscribers.
//!
//! State is a set of named *parts* (`core`, `hyprland`, `projects`, ...),
//! each a JSON value owned by one feature module. A module replaces its part
//! wholesale with [`StateHub::set`]; subscribers receive the new value of
//! that part. Parts are coarse on purpose: the UI can bind
//! `state.projects` directly, and nobody has to apply diffs in QML.
//!
//! A feature adds state by picking a new part name, documenting it in
//! `docs/protocol.md`, and calling `set` whenever its value changes.
//!
//! Some things are moments rather than state (a toast appearing). A feature
//! sends those with [`StateHub::emit`]: every subscribed connection receives
//! them as a JSON-RPC notification named after the event, and nobody who
//! subscribes later sees them.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::Value;
use tokio::sync::broadcast;

/// One change: `part` now has `value`. `seq` increases by one per change, so
/// a client can tell it missed something.
#[derive(Debug, Clone)]
pub struct Update {
    pub seq: u64,
    pub part: String,
    pub value: Value,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub seq: u64,
    pub parts: BTreeMap<String, Value>,
}

impl Snapshot {
    /// The parts named in `filter` (all of them for `None`), as one object.
    pub fn to_json(&self, filter: Option<&[String]>) -> Value {
        let state: serde_json::Map<String, Value> = self
            .parts
            .iter()
            .filter(|(name, _)| filter.is_none_or(|f| f.iter().any(|n| n == *name)))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        serde_json::json!({ "seq": self.seq, "state": state })
    }
}

/// A one-off notification for subscribers, outside the state stream.
#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub params: Value,
}

pub struct StateHub {
    inner: Mutex<Snapshot>,
    tx: broadcast::Sender<Update>,
    events: broadcast::Sender<Event>,
}

impl Default for StateHub {
    fn default() -> Self {
        Self::new()
    }
}

impl StateHub {
    pub fn new() -> Self {
        // A subscriber this far behind gets a fresh snapshot instead (see
        // rpc::server), so the bound only trades memory for resyncs.
        let (tx, _) = broadcast::channel(256);
        let (events, _) = broadcast::channel(256);
        Self {
            inner: Mutex::new(Snapshot {
                seq: 0,
                parts: BTreeMap::new(),
            }),
            tx,
            events,
        }
    }

    /// Replaces `part`. Does nothing if the value is unchanged, so callers
    /// can publish freely after every recomputation.
    pub fn set(&self, part: &str, value: Value) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.parts.get(part) == Some(&value) {
            return;
        }
        inner.seq += 1;
        inner.parts.insert(part.to_owned(), value.clone());
        // Sent under the lock so updates go out in seq order. An error only
        // means nobody is subscribed.
        let _ = self.tx.send(Update {
            seq: inner.seq,
            part: part.to_owned(),
            value,
        });
    }

    pub fn snapshot(&self) -> Snapshot {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Sends `method` with `params` to every subscribed connection. Events
    /// are not stored: a client that is not subscribed at that moment
    /// misses it, so only use this for things that are also reflected in
    /// some part, or that do not matter once missed.
    pub fn emit(&self, method: &str, params: Value) {
        // An error only means nobody is subscribed.
        let _ = self.events.send(Event {
            method: method.to_owned(),
            params,
        });
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Subscribes, then snapshots, so no update falls between the two: the
    /// receiver may hold updates the snapshot already includes, which the
    /// caller skips by `seq`.
    pub fn subscribe(&self) -> (broadcast::Receiver<Update>, Snapshot) {
        let rx = self.tx.subscribe();
        (rx, self.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unchanged_values_are_not_republished() {
        let hub = StateHub::new();
        let (mut rx, _) = hub.subscribe();
        hub.set("projects", json!([]));
        hub.set("projects", json!([]));
        hub.set("core", json!({"version": "x"}));
        assert_eq!(rx.try_recv().unwrap().seq, 1);
        let second = rx.try_recv().unwrap();
        assert_eq!((second.seq, second.part.as_str()), (2, "core"));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn events_reach_current_subscribers_only() {
        let hub = StateHub::new();
        hub.emit("test.before", json!(0));
        let mut rx = hub.events();
        hub.emit("test.toast", json!({"id": 1}));
        let event = rx.try_recv().unwrap();
        assert_eq!(event.method, "test.toast");
        assert_eq!(event.params, json!({"id": 1}));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn snapshot_filters_parts() {
        let hub = StateHub::new();
        hub.set("a", json!(1));
        hub.set("b", json!(2));
        let snap = hub.snapshot().to_json(Some(&["b".to_owned()]));
        assert_eq!(snap, json!({"seq": 2, "state": {"b": 2}}));
    }
}

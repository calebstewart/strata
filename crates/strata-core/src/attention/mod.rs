//! Attention: what joins notifications, agents, the lock screen and the
//! comms space. Each piece lives in its own feature; this module only wires
//! them together, so none of them has to know about the others.
//!
//! - [`agents`]: hook-watched agents that need the user become notifications through the
//!   attention router, one per agent at most, withdrawn when the agent moves
//!   on. Clicking one focuses the agent's project.
//! - [`requests`]: a hosted agent's permission requests and questions become
//!   toasts with Allow and Deny (never "always allow"), answered through the agent
//!   service.
//! - [`modes`]: a hosted agent going into Bypass or Auto (it no longer asks
//!   about everything) gets a toast saying so.
//! - [`limits`]: an agent stopped by a usage limit, a limit window nearly
//!   used up and the week's spend past a set amount get toasts; a limited
//!   hosted agent's has Resume at reset.
//! - [`turns`]: a hosted agent's long turn that ends (done, or failed)
//!   while the user is not in its agent window plays a sound (#421).
//! - [`screencast`]: while the screen is shared (a Hyprland screencast runs),
//!   nothing toasts; notifications go to the history, unread.
//! - [`battery`]: low and critical battery warnings from UPower, and the
//!   optional suspend or hibernate at critical.
//! - [`comms`]: activating a notification from a comms app (Signal, the
//!   Discord client) shows `special:comms` on that app's window.
//! - `attention.counts` (below): numbers, and only numbers, for the lock
//!   screen, which must never receive content.

pub mod agents;
pub mod battery;
pub mod comms;
pub mod limits;
pub mod modes;
pub mod requests;
pub mod screencast;
pub mod turns;

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use crate::rpc::Registry;
use crate::state::{Snapshot, StateHub};

/// `{unread, agentsRunning, agentsWaiting, badgedApps, urgentApps}` from the
/// `notifications`, `agents` and `badges` (#561) parts. A missing part
/// counts as zero. `badgedApps` is every app with a badge shown,
/// `urgentApps` those whose urgent pulse is approved.
///
/// This is what the lock screen shows. It reads the parts rather than the
/// features so that the lock's method can only ever see what is counted
/// here: there is no path from it to a summary, a body or a name.
pub fn counts(snapshot: &Snapshot) -> Value {
    let unread = snapshot
        .parts
        .get("notifications")
        .and_then(|n| n.get("unread"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let states: Vec<&str> = snapshot
        .parts
        .get("agents")
        .and_then(Value::as_array)
        .map(|agents| {
            agents
                .iter()
                .filter_map(|a| a.get("state").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let count = |wanted: &[&str]| states.iter().filter(|s| wanted.contains(s)).count();
    let badges: Vec<&Value> = snapshot
        .parts
        .get(crate::badges::PART)
        .and_then(|b| b.get("badges"))
        .and_then(Value::as_array)
        .map(|b| b.iter().collect())
        .unwrap_or_default();
    let urgent = badges
        .iter()
        .filter(|b| b.get("pulse").and_then(Value::as_bool) == Some(true))
        .count();
    json!({
        "unread": unread,
        "agentsRunning": count(&["running"]),
        "agentsWaiting": count(&["needs_permission", "waiting_input"]),
        "badgedApps": badges.len(),
        "urgentApps": urgent,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, hub: Arc<StateHub>) {
    registry.register("attention.counts", move |_: NoParams| {
        let hub = hub.clone();
        async move { Ok::<_, RpcError>(counts(&hub.snapshot())) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_numbers_only() {
        let hub = StateHub::new();
        assert_eq!(
            counts(&hub.snapshot()),
            json!({"unread": 0, "agentsRunning": 0, "agentsWaiting": 0, "badgedApps": 0, "urgentApps": 0})
        );

        hub.set(
            "notifications",
            json!({"unread": 3, "history": [{"summary": "secret"}]}),
        );
        hub.set(
            "agents",
            json!([
                {"state": "running", "name": "a"},
                {"state": "running", "name": "b"},
                {"state": "needs_permission", "detail": "rm -rf"},
                {"state": "waiting_input"},
                {"state": "done"},
            ]),
        );
        hub.set(
            "badges",
            json!({"server": "owned", "badges": [
                {"app": "org.example.Chat", "name": "Chat", "count": 3, "pulse": true},
                {"app": "org.example.Mail", "name": "Mail", "count": 12, "pulse": false},
            ]}),
        );
        let value = counts(&hub.snapshot());
        assert_eq!(
            value,
            json!({"unread": 3, "agentsRunning": 2, "agentsWaiting": 2, "badgedApps": 2, "urgentApps": 1})
        );
        // Nothing but integers, whatever the parts hold.
        assert!(value.as_object().unwrap().values().all(Value::is_u64));
    }
}

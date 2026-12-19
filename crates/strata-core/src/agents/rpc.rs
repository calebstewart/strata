//! The `agent.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::{now_ms, AgentService};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventParams {
    /// Which CLI sent it (`claude-code`).
    adapter: String,
    /// The CLI's raw event, unchanged.
    payload: Value,
    /// The agent's process, if the hook could find it.
    #[serde(default)]
    pid: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgetParams {
    id: String,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    // Events are applied in the order they are accepted: the state machine
    // depends on it, and blocking-pool tasks alone could overtake each other.
    // A tokio mutex queues its waiters first-come, first-served.
    let order = Arc::new(tokio::sync::Mutex::new(()));
    registry.register("agent.event", move |p: EventParams| {
        let s = s.clone();
        let order = order.clone();
        async move {
            if !p.payload.is_object() {
                return Err(RpcError::invalid_params("payload must be an object"));
            }
            // `ingest` reads /proc, walks the file system for the project and
            // writes sqlite, so it runs on the blocking pool, not on a
            // runtime thread (hooks can arrive in bursts).
            let _turn = order.lock().await;
            let now = now_ms();
            tokio::task::spawn_blocking(move || s.ingest(&p.adapter, &p.payload, p.pid, now))
                .await
                .map_err(|e| RpcError::internal(format!("agent.event failed: {e}")))?
        }
    });

    let s = service.clone();
    registry.register("agent.list", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.list()) }
    });

    let s = service;
    registry.register("agent.forget", move |p: ForgetParams| {
        let s = s.clone();
        async move { s.forget(&p.id) }
    });
}

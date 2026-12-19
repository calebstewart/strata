//! The `agent.*` methods: what hooks call (`agent.event`), what clients
//! call (`agent.list`, `agent.forget`, `agent.spend`, and `agent.spawn`,
//! `agent.prompt`, `agent.interrupt`, `agent.stop`, `agent.discard` and
//! `agent.worktrees` for hosted agents), and what the agent host calls
//! (`agent.host.*`).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::host::{HostedSession, PeerHost};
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
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpendParams {
    /// The first day to count, YYYY-MM-DD (local time); default this
    /// week's Monday.
    #[serde(default)]
    since: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnParams {
    /// The absolute directory the agent works in.
    cwd: String,
    #[serde(default)]
    prompt: Option<String>,
    /// The worktree's and branch's name; made from the prompt if absent.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromptParams {
    id: String,
    prompt: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachParams {
    #[serde(default)]
    sessions: Vec<HostedSession>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageParams {
    session: String,
    message: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClosedParams {
    session: String,
    #[serde(default)]
    error: Option<String>,
}

pub fn register(registry: &mut Registry, service: Arc<AgentService>) {
    let s = service.clone();
    // Events are applied in the order they are accepted: the state machine
    // depends on it, and blocking-pool tasks alone could overtake each other.
    // A tokio mutex queues its waiters first-come, first-served. The host's
    // reports take the same turn.
    let order = Arc::new(tokio::sync::Mutex::new(()));
    let o = order.clone();
    registry.register("agent.event", move |p: EventParams| {
        let s = s.clone();
        let order = o.clone();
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

    let s = service.clone();
    registry.register("agent.forget", move |p: IdParams| {
        let s = s.clone();
        async move { s.forget_agent(&p.id).await }
    });

    let s = service.clone();
    registry.register("agent.spend", move |p: SpendParams| {
        let s = s.clone();
        async move {
            tokio::task::spawn_blocking(move || s.spend_summary(p.since.as_deref()))
                .await
                .map_err(|e| RpcError::internal(format!("agent.spend failed: {e}")))?
        }
    });

    // Hosted agents.
    let s = service.clone();
    registry.register("agent.spawn", move |p: SpawnParams| {
        let s = s.clone();
        async move { s.spawn(p.cwd, p.prompt, p.name).await }
    });
    let s = service.clone();
    registry.register("agent.prompt", move |p: PromptParams| {
        let s = s.clone();
        async move { s.prompt(&p.id, p.prompt).await }
    });
    let s = service.clone();
    registry.register("agent.interrupt", move |p: IdParams| {
        let s = s.clone();
        async move { s.interrupt(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.stop", move |p: IdParams| {
        let s = s.clone();
        async move { s.stop(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.discard", move |p: IdParams| {
        let s = s.clone();
        async move { s.discard(&p.id).await }
    });
    let s = service.clone();
    registry.register("agent.worktrees", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.worktrees()) }
    });

    // The agent host. Attaching makes the calling connection the host:
    // strata-core sends it `agent.host.*` requests until it closes.
    let s = service.clone();
    registry.register_peer("agent.host.attach", move |p: AttachParams, peer| {
        let s = s.clone();
        async move {
            if peer.is_closed() {
                return Err(RpcError::invalid_params(
                    "agent.host.attach needs a connection to call back",
                ));
            }
            let (generation, orphans) =
                s.host_attach(Arc::new(PeerHost(peer.clone())), p.sessions, now_ms())?;
            let watch = s.clone();
            tokio::spawn(async move {
                peer.closed().await;
                watch.host_detach(generation, now_ms());
            });
            if !orphans.is_empty() {
                let s = s.clone();
                tokio::spawn(async move { s.stop_orphans(orphans).await });
            }
            Ok::<_, RpcError>(json!({}))
        }
    });

    let s = service.clone();
    let o = order.clone();
    registry.register("agent.host.message", move |p: MessageParams| {
        let s = s.clone();
        let order = o.clone();
        async move {
            let _turn = order.lock().await;
            let now = now_ms();
            tokio::task::spawn_blocking(move || s.host_message(&p.session, &p.message, now))
                .await
                .map_err(|e| RpcError::internal(format!("agent.host.message failed: {e}")))?
        }
    });

    let s = service;
    registry.register("agent.host.closed", move |p: ClosedParams| {
        let s = s.clone();
        let order = order.clone();
        async move {
            let _turn = order.lock().await;
            s.host_closed(&p.session, p.error, now_ms())
        }
    });
}

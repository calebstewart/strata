//! The `session.*` methods: the palette's power actions ask apps before the
//! session ends, and say when they go ahead (docs/protocol.md).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::{EndAction, Inhibits};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EndParams {
    action: EndAction,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

/// `awake`: the agents' hold, let go before a suspend (logind would
/// refuse it otherwise).
pub fn register(registry: &mut Registry, inhibits: Arc<Inhibits>, awake: Arc<crate::awake::Awake>) {
    let s = inhibits.clone();
    registry.register("session.queryEnd", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.query_end().await) }
    });

    let s = inhibits.clone();
    registry.register("session.cancelEnd", move |_: NoParams| {
        let s = s.clone();
        async move {
            s.cancel_end().await;
            Ok::<Value, RpcError>(json!({}))
        }
    });

    let s = inhibits;
    registry.register("session.end", move |p: EndParams| {
        let s = s.clone();
        let awake = awake.clone();
        async move {
            if p.action == EndAction::Suspend {
                awake.let_go_for_suspend("suspend anyway").await;
            }
            Ok::<Value, RpcError>(s.end(p.action).await)
        }
    });
}

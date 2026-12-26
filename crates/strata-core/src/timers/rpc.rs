//! The `timer.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::{Start, Timers};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CancelParams {
    id: i64,
}

pub fn register(registry: &mut Registry, service: Arc<Timers>) {
    let s = service.clone();
    registry.register("timer.start", move |p: Start| {
        let s = s.clone();
        async move { s.start(p) }
    });

    let s = service;
    registry.register("timer.cancel", move |p: CancelParams| {
        let s = s.clone();
        async move { s.cancel(p.id).map(|()| json!({})) as Result<Value, RpcError> }
    });
}

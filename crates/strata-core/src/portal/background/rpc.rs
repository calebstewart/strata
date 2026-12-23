//! `background.stop`: stops an app the frontend lists as running in the
//! background (docs/protocol.md).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Background;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopParams {
    instance: String,
}

pub fn register(registry: &mut Registry, background: Arc<Background>) {
    registry.register("background.stop", move |p: StopParams| {
        let b = background.clone();
        async move {
            let stopping = b.stop(&p.instance)?;
            Ok::<Value, RpcError>(json!({ "stopping": stopping }))
        }
    });
}

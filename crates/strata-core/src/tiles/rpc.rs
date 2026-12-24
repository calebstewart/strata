//! The `tiles.*` methods (docs/protocol.md): the overlay's request rows
//! and the user's actions on external tiles.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Tiles;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveParams {
    key: String,
    allow: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionParams {
    key: String,
    action: String,
    #[serde(default)]
    value: Value,
}

pub fn register(registry: &mut Registry, tiles: Arc<Tiles>) {
    let t = tiles.clone();
    registry.register("tiles.approve", move |p: ApproveParams| {
        let t = t.clone();
        async move {
            t.approve(&p.key, p.allow).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });

    let t = tiles;
    registry.register("tiles.action", move |p: ActionParams| {
        let t = t.clone();
        async move {
            t.action(&p.key, &p.action, &p.value).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
}

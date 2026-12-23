//! The `permissions.*` methods (docs/protocol.md): the palette's
//! Permissions mode.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Permissions;
use crate::rpc::Registry;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    table: String,
    id: String,
    app: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    table: String,
    id: String,
    app: String,
    value: String,
}

pub fn register(registry: &mut Registry, permissions: Arc<Permissions>) {
    let p = permissions.clone();
    registry.register("permissions.list", move |_: NoParams| {
        let p = p.clone();
        async move { p.list().await }
    });

    let p = permissions.clone();
    registry.register("permissions.set", move |s: SetParams| {
        let p = p.clone();
        async move {
            p.set(&s.table, &s.id, &s.app, &s.value).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });

    let p = permissions;
    registry.register("permissions.remove", move |w: Which| {
        let p = p.clone();
        async move {
            p.remove(&w.table, &w.id, &w.app).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
}

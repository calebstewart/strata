//! The `nightLight.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::NightLight;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    on: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<NightLight>) {
    let s = service.clone();
    registry.register("nightLight.set", move |p: SetParams| {
        let s = s.clone();
        async move { s.set(p.on).await }
    });

    let s = service;
    registry.register("nightLight.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

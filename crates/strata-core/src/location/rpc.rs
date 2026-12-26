//! The `location.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::Location;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    enabled: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<Location>) {
    let s = service.clone();
    registry.register("location.set", move |p: SetParams| {
        let s = s.clone();
        async move { s.set(p.enabled) }
    });

    let s = service;
    registry.register("location.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get()) }
    });
}

//! The `awake.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::Awake;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    on: bool,
    /// How long, from now; until turned off when absent.
    #[serde(default)]
    minutes: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<Awake>) {
    let s = service.clone();
    registry.register("awake.set", move |p: SetParams| {
        let s = s.clone();
        async move { s.set(p.on, p.minutes).await }
    });

    let s = service;
    registry.register("awake.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

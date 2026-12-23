//! The `vpn.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::VpnService;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionParams {
    uuid: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<VpnService>) {
    let s = service.clone();
    registry.register("vpn.up", move |p: ConnectionParams| {
        let s = s.clone();
        async move { s.up(&p.uuid).await }
    });

    let s = service.clone();
    registry.register("vpn.down", move |p: ConnectionParams| {
        let s = s.clone();
        async move { s.down(&p.uuid).await }
    });

    let s = service;
    registry.register("vpn.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

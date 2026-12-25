//! `desktop.shown` and the `weather.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::Weather;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShownParams {
    monitors: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<Weather>) {
    let s = service.clone();
    registry.register_peer("desktop.shown", move |p: ShownParams, peer| {
        let s = s.clone();
        async move {
            s.shown(peer, p.monitors).await?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });

    let s = service.clone();
    registry.register("weather.refresh", move |_: NoParams| {
        let s = s.clone();
        async move { s.refresh().await }
    });

    let s = service;
    registry.register("weather.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

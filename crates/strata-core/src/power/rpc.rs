//! The `power.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::{ChargeMode, PowerService};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileParams {
    profile: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChargeParams {
    mode: ChargeMode,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<PowerService>) {
    let s = service.clone();
    registry.register("power.setProfile", move |p: ProfileParams| {
        let s = s.clone();
        async move { s.set_profile(&p.profile).await }
    });

    let s = service.clone();
    registry.register("power.setChargeLimit", move |p: ChargeParams| {
        let s = s.clone();
        async move { s.set_charge_limit(p.mode).await }
    });

    let s = service;
    registry.register("power.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

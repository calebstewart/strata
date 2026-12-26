//! The `wifi.*` methods (#432).

use std::sync::Arc;

use serde::Deserialize;

use super::WifiService;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinParams {
    ssid: String,
    #[serde(default)]
    hidden: bool,
}

pub fn register(registry: &mut Registry, service: Arc<WifiService>) {
    registry.register("wifi.join", move |p: JoinParams| {
        let s = service.clone();
        async move { s.join(&p.ssid, p.hidden) }
    });
}

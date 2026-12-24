//! The `calendar.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::Calendar;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddParams {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, service: Arc<Calendar>) {
    let s = service.clone();
    registry.register("calendar.add", move |p: AddParams| {
        let s = s.clone();
        async move { s.add(&p.url).await }
    });

    let s = service.clone();
    registry.register("calendar.remove", move |p: IdParams| {
        let s = s.clone();
        async move { s.remove(&p.id).await }
    });

    let s = service.clone();
    registry.register("calendar.forget", move |_: NoParams| {
        let s = s.clone();
        async move { s.forget().await }
    });

    let s = service.clone();
    registry.register("calendar.refresh", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.refresh().await) }
    });

    let s = service;
    registry.register("calendar.get", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.get().await) }
    });
}

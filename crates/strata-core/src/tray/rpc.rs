//! The `tray.*` methods (docs/protocol.md).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Tray;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuParams {
    id: String,
    #[serde(default)]
    parent: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollParams {
    id: String,
    delta: i32,
    #[serde(default)]
    horizontal: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventParams {
    id: String,
    entry: i32,
}

pub fn register(registry: &mut Registry, tray: Arc<Tray>) {
    let t = tray.clone();
    registry.register("tray.activate", move |p: IdParams| {
        let t = t.clone();
        async move {
            let menu = t.activate(&p.id).await?;
            Ok::<Value, RpcError>(json!({ "menu": menu }))
        }
    });
    let t = tray.clone();
    registry.register("tray.secondaryActivate", move |p: IdParams| {
        let t = t.clone();
        async move {
            t.secondary_activate(&p.id).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let t = tray.clone();
    registry.register("tray.scroll", move |p: ScrollParams| {
        let t = t.clone();
        async move {
            t.scroll(&p.id, p.delta, p.horizontal).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let t = tray.clone();
    registry.register("tray.menu", move |p: MenuParams| {
        let t = t.clone();
        async move { t.menu(&p.id, p.parent).await }
    });
    let t = tray.clone();
    registry.register("tray.menuClosed", move |p: IdParams| {
        let t = t.clone();
        async move {
            t.menu_closed(&p.id);
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let t = tray;
    registry.register("tray.menuEvent", move |p: EventParams| {
        let t = t.clone();
        async move {
            t.menu_event(&p.id, p.entry).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
}

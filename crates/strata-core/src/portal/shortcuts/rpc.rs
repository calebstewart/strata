//! The `shortcuts.*` methods (docs/protocol.md): the palette's Keys list,
//! the approval card's key capture, and `strata shortcuts`.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use super::Shortcuts;
use crate::rpc::Registry;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

/// One shortcut by `name`, or by `app` and `id`; `remove` takes `app`
/// alone for all of an app's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    #[serde(default)]
    name: Option<u64>,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RebindParams {
    #[serde(default)]
    name: Option<u64>,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    id: Option<String>,
    /// A combo, or null for no key.
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckParams {
    key: String,
    /// The shortcut the key would be for: its own key is not a conflict.
    #[serde(default)]
    name: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureParams {
    on: bool,
}

fn names(s: &Shortcuts, which: &Which, whole_app: bool) -> Result<Vec<u64>, RpcError> {
    if let Some(name) = which.name {
        return Ok(vec![name]);
    }
    let Some(app) = &which.app else {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "name, or app (and id), is required",
        ));
    };
    if which.id.is_none() && !whole_app {
        return Err(RpcError::new(codes::INVALID_PARAMS, "id is required"));
    }
    let found = s.find(app, which.id.as_deref());
    if found.is_empty() {
        let what = match &which.id {
            Some(id) => format!("{app} has no shortcut {id}"),
            None => format!("{app} has no shortcuts"),
        };
        return Err(RpcError::new(codes::NOT_FOUND, what));
    }
    Ok(found)
}

pub fn register(registry: &mut Registry, shortcuts: Arc<Shortcuts>) {
    let s = shortcuts.clone();
    registry.register("shortcuts.list", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.list()) }
    });

    let s = shortcuts.clone();
    registry.register("shortcuts.remove", move |p: Which| {
        let s = s.clone();
        async move {
            let names = names(&s, &p, true)?;
            let removed = s.remove(&names).await;
            if removed == 0 {
                return Err(RpcError::new(codes::NOT_FOUND, "no such app shortcut"));
            }
            Ok::<Value, RpcError>(json!({ "removed": removed }))
        }
    });

    let s = shortcuts.clone();
    registry.register("shortcuts.rebind", move |p: RebindParams| {
        let s = s.clone();
        async move {
            let which = Which {
                name: p.name,
                app: p.app,
                id: p.id,
            };
            let names = names(&s, &which, false)?;
            s.rebind(names[0], p.key.as_deref()).await
        }
    });

    let s = shortcuts.clone();
    registry.register("shortcuts.check", move |p: CheckParams| {
        let s = s.clone();
        async move { Ok::<Value, RpcError>(s.check(&p.key, p.name).await) }
    });

    let s = shortcuts;
    registry.register("shortcuts.capture", move |p: CaptureParams| {
        let s = s.clone();
        async move {
            s.capture(p.on).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
}

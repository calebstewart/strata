//! The `commands.*` methods (docs/protocol.md): the user's pick of an
//! external command, and what is typed in a view the app filters.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Commands;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InvokeParams {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChooseParams {
    view: String,
    item: String,
    #[serde(default)]
    action: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackParams {
    view: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryParams {
    view: String,
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

pub fn register(registry: &mut Registry, commands: Arc<Commands>) {
    let c = commands.clone();
    registry.register("commands.choose", move |p: ChooseParams| {
        let c = c.clone();
        async move {
            let opens = c.choose(&p.view, &p.item, &p.action).await?;
            Ok::<Value, RpcError>(json!({ "opens": opens }))
        }
    });
    let c = commands.clone();
    registry.register("commands.query", move |p: QueryParams| {
        let c = c.clone();
        async move {
            c.query(&p.view, &p.text)?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let c = commands.clone();
    registry.register("commands.back", move |p: BackParams| {
        let c = c.clone();
        async move {
            c.back(&p.view).await?;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    let c = commands.clone();
    registry.register("commands.dismiss", move |_: NoParams| {
        let c = c.clone();
        async move {
            c.dismiss().await;
            Ok::<Value, RpcError>(json!({}))
        }
    });
    registry.register("commands.invoke", move |p: InvokeParams| {
        let c = commands.clone();
        async move {
            let opens = c.invoke(&p.key).await?;
            Ok::<Value, RpcError>(json!({ "opens": opens }))
        }
    });
}

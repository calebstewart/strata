//! The `commands.*` methods (docs/protocol.md): the user's pick of an
//! external command.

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

pub fn register(registry: &mut Registry, commands: Arc<Commands>) {
    registry.register("commands.invoke", move |p: InvokeParams| {
        let c = commands.clone();
        async move {
            let opens = c.invoke(&p.key).await?;
            Ok::<Value, RpcError>(json!({ "opens": opens }))
        }
    });
}

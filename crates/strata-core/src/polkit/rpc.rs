//! The `polkit.*` methods (#359).
//!
//! `polkit.respond` carries what the user typed, so it is not a typed
//! params struct: serde's error for a malformed call quotes the value it
//! could not take (`invalid type: string "…"`), and the RPC server logs a
//! failed call's error. Its params are read by hand, and its errors never
//! say what was sent.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::{Agent, Secret};
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VisibleParams {
    id: u64,
    visible: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentityParams {
    id: u64,
    uid: u32,
}

fn gone(id: u64) -> RpcError {
    RpcError::not_found(format!("no polkit request {id}"))
}

/// `{ id, text }`, read without quoting either in an error.
fn respond_params(params: Value) -> Result<(u64, Secret), RpcError> {
    const SHAPE: &str = "polkit.respond takes { id: number, text: string }";
    let Value::Object(mut map) = params else {
        return Err(RpcError::invalid_params(SHAPE));
    };
    let id = map.get("id").and_then(Value::as_u64);
    let text = match map.remove("text") {
        Some(Value::String(text)) => Some(Secret::new(text)),
        _ => None,
    };
    if map.keys().any(|k| k != "id") {
        return Err(RpcError::invalid_params(SHAPE));
    }
    match (id, text) {
        (Some(id), Some(text)) => Ok((id, text)),
        _ => Err(RpcError::invalid_params(SHAPE)),
    }
}

pub fn register(registry: &mut Registry, agent: Arc<Agent>) {
    let a = agent.clone();
    registry.register("polkit.shown", move |p: IdParams| {
        let a = a.clone();
        async move {
            if a.shown(p.id) {
                Ok(Value::Null)
            } else {
                Err(gone(p.id))
            }
        }
    });

    let a = agent.clone();
    registry.register("polkit.visible", move |p: VisibleParams| {
        let a = a.clone();
        async move {
            if a.visible(p.id, p.visible) {
                Ok(Value::Null)
            } else {
                Err(gone(p.id))
            }
        }
    });

    let a = agent.clone();
    registry.register("polkit.respond", move |params: Value| {
        let a = a.clone();
        async move {
            let (id, secret) = respond_params(params)?;
            if a.respond(id, secret) {
                Ok(Value::Null)
            } else {
                Err(gone(id))
            }
        }
    });

    let a = agent.clone();
    registry.register("polkit.identity", move |p: IdentityParams| {
        let a = a.clone();
        async move {
            if a.pick(p.id, p.uid) {
                Ok(Value::Null)
            } else {
                Err(gone(p.id))
            }
        }
    });

    let a = agent;
    registry.register("polkit.cancel", move |p: IdParams| {
        let a = a.clone();
        async move { Ok::<Value, RpcError>(json!({ "cancelled": a.cancel(p.id) })) }
    });
}

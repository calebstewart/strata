//! The `secrets.*` methods (#432).
//!
//! `secrets.respond` carries what the user typed, so it is not a typed
//! params struct: serde's error for a malformed call quotes the value it
//! could not take, and the RPC server logs a failed call's error. Its
//! params are read by hand, and its errors never say what was sent.

use std::collections::HashMap;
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

fn gone(id: u64) -> RpcError {
    RpcError::not_found(format!("no secrets request {id}"))
}

/// `{ id, values: { key: string } }`, read without quoting any of it in
/// an error.
pub fn respond_params(params: Value) -> Result<(u64, HashMap<String, Secret>), RpcError> {
    const SHAPE: &str = "secrets.respond takes { id: number, values: { key: string } }";
    let Value::Object(mut map) = params else {
        return Err(RpcError::invalid_params(SHAPE));
    };
    let id = map.get("id").and_then(Value::as_u64);
    let values = match map.remove("values") {
        Some(Value::Object(values)) => {
            let mut out = HashMap::new();
            let mut ok = true;
            for (key, value) in values {
                match value {
                    Value::String(text) => {
                        out.insert(key, Secret::new(text));
                    }
                    _ => ok = false,
                }
            }
            ok.then_some(out)
        }
        _ => None,
    };
    if map.keys().any(|k| k != "id") {
        return Err(RpcError::invalid_params(SHAPE));
    }
    match (id, values) {
        (Some(id), Some(values)) => Ok((id, values)),
        _ => Err(RpcError::invalid_params(SHAPE)),
    }
}

pub fn register(registry: &mut Registry, agent: Arc<Agent>) {
    let a = agent.clone();
    registry.register("secrets.shown", move |p: IdParams| {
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
    registry.register("secrets.respond", move |params: Value| {
        let a = a.clone();
        async move {
            let (id, values) = respond_params(params)?;
            if a.respond(id, values) {
                Ok(Value::Null)
            } else {
                Err(gone(id))
            }
        }
    });

    let a = agent;
    registry.register("secrets.cancel", move |p: IdParams| {
        let a = a.clone();
        async move { Ok::<Value, RpcError>(json!({ "cancelled": a.cancel(p.id) })) }
    });
}

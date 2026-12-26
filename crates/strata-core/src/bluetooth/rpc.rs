//! The `bluetooth.*` methods (#438).
//!
//! `bluetooth.respond` carries a PIN or passkey the user typed, so it is
//! read by hand as `polkit.respond` is (see crate::polkit::rpc): serde's
//! error for a malformed call quotes the value, and the RPC server logs a
//! failed call's error. Its errors never say what was sent.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::{Agent, Responded};
use crate::polkit::Secret;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairParams {
    address: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

fn gone(id: u64) -> RpcError {
    RpcError::not_found(format!("no Bluetooth request {id}"))
}

const SHAPE: &str = "bluetooth.respond takes { id: number, text: string }";

/// `{ id, text }`, read without quoting either in an error.
fn respond_params(params: Value) -> Result<(u64, Secret), RpcError> {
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
    // Held open until the pairing ends; the error's message is what the
    // palette's row says.
    let a = agent.clone();
    registry.register("bluetooth.pair", move |p: PairParams| {
        let a = a.clone();
        async move {
            // Its own task, so a shell that goes away mid-pairing does not
            // leave BlueZ half way: the pairing ends on its own terms.
            let task = tokio::spawn(async move { a.pair(&p.address).await });
            match task.await {
                Ok(Ok(connected)) => Ok(json!({ "paired": true, "connected": connected })),
                Ok(Err(why)) => Err(RpcError::internal(why)),
                Err(_) => Err(RpcError::internal("Pairing failed")),
            }
        }
    });

    let a = agent.clone();
    registry.register("bluetooth.shown", move |p: IdParams| {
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
    registry.register("bluetooth.confirm", move |p: IdParams| {
        let a = a.clone();
        async move {
            if a.confirm(p.id) {
                Ok(Value::Null)
            } else {
                Err(gone(p.id))
            }
        }
    });

    let a = agent.clone();
    registry.register("bluetooth.respond", move |params: Value| {
        let a = a.clone();
        async move {
            let (id, secret) = respond_params(params)?;
            match a.respond(id, secret) {
                Responded::Sent => Ok(Value::Null),
                Responded::Gone => Err(gone(id)),
                // Retyped, not a failed pairing. The error says what is
                // wanted, never what came.
                Responded::Invalid(wanted) => Err(RpcError::invalid_params(wanted)),
            }
        }
    });

    let a = agent;
    registry.register("bluetooth.cancel", move |_: NoParams| {
        let a = a.clone();
        async move { Ok::<Value, RpcError>(json!({ "cancelled": a.cancel().await })) }
    });
}

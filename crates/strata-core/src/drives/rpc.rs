//! The `drives.*` methods (#435).
//!
//! `drives.respond` carries a LUKS passphrase, so it is read by hand as
//! `secrets.respond` is (see crate::secrets::rpc): serde's error for a
//! malformed call quotes the value, and the RPC server logs a failed
//! call's error. Its errors never say what was sent.
//!
//! Mount, eject and respond run in a task of their own and answer when
//! udisks has, so a shell that goes away mid-call does not leave a drive
//! half done. What became of them is also in a notice.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use strata_ipc::RpcError;

use super::Drives;
use crate::polkit::Secret;
use crate::rpc::Registry;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DriveParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

const SHAPE: &str = "drives.respond takes { id: string, values: { passphrase: string } }";

/// `{ id, values: { passphrase } }`, read without quoting either in an
/// error.
pub fn respond_params(params: Value) -> Result<(String, Secret), RpcError> {
    let Value::Object(mut map) = params else {
        return Err(RpcError::invalid_params(SHAPE));
    };
    let id = match map.remove("id") {
        Some(Value::String(id)) => Some(id),
        _ => None,
    };
    let passphrase = match map.remove("values") {
        Some(Value::Object(mut values)) => {
            let passphrase = match values.remove("passphrase") {
                Some(Value::String(text)) => Some(Secret::new(text)),
                _ => None,
            };
            // Anything else in it is wiped as it goes.
            for (_, value) in values {
                if let Value::String(text) = value {
                    drop(Secret::new(text));
                }
            }
            passphrase
        }
        _ => None,
    };
    if !map.is_empty() {
        return Err(RpcError::invalid_params(SHAPE));
    }
    match (id, passphrase) {
        (Some(id), Some(passphrase)) => Ok((id, passphrase)),
        _ => Err(RpcError::invalid_params(SHAPE)),
    }
}

fn spawned(task: Result<Result<(), String>, tokio::task::JoinError>) -> Result<Value, RpcError> {
    match task {
        Ok(Ok(())) => Ok(Value::Null),
        Ok(Err(why)) => Err(RpcError::internal(why)),
        Err(_) => Err(RpcError::internal("The drive's task failed")),
    }
}

pub fn register(registry: &mut Registry, drives: Arc<Drives>) {
    let d = drives.clone();
    registry.register("drives.mount", move |p: DriveParams| {
        let d = d.clone();
        async move { spawned(tokio::spawn(async move { d.mount(&p.id).await }).await) }
    });

    let d = drives.clone();
    registry.register("drives.eject", move |p: DriveParams| {
        let d = d.clone();
        async move { spawned(tokio::spawn(async move { d.eject(&p.id).await }).await) }
    });

    let d = drives.clone();
    registry.register("drives.open", move |p: DriveParams| {
        let d = d.clone();
        async move {
            d.open(&p.id)
                .map(|()| Value::Null)
                .map_err(RpcError::internal)
        }
    });

    let d = drives.clone();
    registry.register("drives.unlock", move |p: DriveParams| {
        let d = d.clone();
        async move {
            d.ask_unlock(&p.id)
                .map(|()| Value::Null)
                .map_err(RpcError::internal)
        }
    });

    let d = drives.clone();
    registry.register("drives.shown", move |p: DriveParams| {
        let d = d.clone();
        async move {
            if d.shown(&p.id) {
                Ok(Value::Null)
            } else {
                Err(RpcError::not_found(format!("no drive request {}", p.id)))
            }
        }
    });

    let d = drives.clone();
    registry.register("drives.cancel", move |p: DriveParams| {
        let d = d.clone();
        async move {
            if d.cancel(&p.id) {
                Ok(Value::Null)
            } else {
                Err(RpcError::not_found(format!("no drive request {}", p.id)))
            }
        }
    });

    let d = drives.clone();
    registry.register("drives.respond", move |params: Value| {
        let d = d.clone();
        async move {
            let (id, passphrase) = respond_params(params)?;
            d.take_request(&id).map_err(RpcError::not_found)?;
            spawned(tokio::spawn(async move { d.respond(&id, passphrase).await }).await)
        }
    });

    // The shade asks as it opens: the free space is read again.
    let d = drives;
    registry.register("drives.refresh", move |_: NoParams| {
        let d = d.clone();
        async move {
            d.refresh().await;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
}

//! JSON-RPC method registry.
//!
//! Each feature module exposes a `register(&mut Registry, ...)` function that
//! adds its methods, named `<feature>.<verb>` (`project.open`,
//! `notification.list`, ...). main.rs calls every module's `register`; no
//! module edits another's methods. The connection handling, and the methods
//! that belong to the connection rather than a feature (`state.subscribe`),
//! live in [`server`]. A method that needs to call its client back (the
//! agent host) registers with [`Registry::register_peer`] and gets the
//! connection's [`Peer`].

pub mod peer;
pub mod server;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
pub use strata_ipc::RpcError;

pub use peer::Peer;

pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Value, RpcError>> + Send>>;
type Handler = Arc<dyn Fn(Value, Arc<Peer>) -> HandlerFuture + Send + Sync>;

#[derive(Default)]
pub struct Registry {
    methods: BTreeMap<String, Handler>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Panics if the name is taken: that is a programming error, caught the
    /// first time the daemon starts.
    fn insert(&mut self, method: &str, handler: Handler) {
        let previous = self.methods.insert(method.to_owned(), handler);
        assert!(previous.is_none(), "RPC method {method} registered twice");
    }

    /// Registers a method with typed params and result. Absent params
    /// deserialize from `{}`, so a params struct whose fields all have
    /// defaults makes every param optional.
    pub fn register<P, R, F, Fut>(&mut self, method: &str, handler: F)
    where
        P: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: Fn(P) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R, RpcError>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.register_peer(method, move |params: P, _peer| handler(params));
    }

    /// As [`register`](Self::register), and the handler also gets the
    /// calling connection, to send it requests of its own later.
    pub fn register_peer<P, R, F, Fut>(&mut self, method: &str, handler: F)
    where
        P: DeserializeOwned + Send + 'static,
        R: Serialize + Send + 'static,
        F: Fn(P, Arc<Peer>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R, RpcError>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.insert(
            method,
            Arc::new(move |params: Value, peer: Arc<Peer>| {
                let handler = handler.clone();
                Box::pin(async move {
                    let params = if params.is_null() {
                        Value::Object(Default::default())
                    } else {
                        params
                    };
                    let params: P = serde_json::from_value(params)
                        .map_err(|e| RpcError::invalid_params(e.to_string()))?;
                    let result = handler(params, peer).await?;
                    serde_json::to_value(result).map_err(|e| RpcError::internal(e.to_string()))
                })
            }),
        );
    }

    /// Calls a method with no connection behind it, from a test: a peer
    /// method sees a closed peer.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.call_from(method, params, Arc::new(Peer::detached()))
            .await
    }

    /// Calls a method on behalf of the connection `peer`.
    pub async fn call_from(
        &self,
        method: &str,
        params: Value,
        peer: Arc<Peer>,
    ) -> Result<Value, RpcError> {
        let handler = self.methods.get(method).cloned().ok_or_else(|| {
            RpcError::new(
                strata_ipc::codes::METHOD_NOT_FOUND,
                format!("unknown method {method}"),
            )
        })?;
        handler(params, peer).await
    }
}

/// Methods that belong to the daemon itself rather than a feature.
pub fn register_core(registry: &mut Registry, hub: Arc<crate::state::StateHub>) {
    #[derive(serde::Deserialize)]
    struct NoParams {}

    registry.register("core.ping", |_: NoParams| async {
        Ok::<_, RpcError>(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": strata_ipc::PROTOCOL_VERSION,
        }))
    });

    #[derive(serde::Deserialize, Default)]
    #[serde(default, deny_unknown_fields)]
    struct GetParams {
        parts: Option<Vec<String>>,
    }
    registry.register("state.get", move |p: GetParams| {
        let hub = hub.clone();
        async move { Ok::<_, RpcError>(hub.snapshot().to_json(p.parts.as_deref())) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    struct Params {
        #[serde(default)]
        name: Option<String>,
    }

    fn registry() -> Registry {
        let mut registry = Registry::new();
        registry.register("test.greet", |p: Params| async move {
            Ok::<_, RpcError>(format!("hello {}", p.name.unwrap_or("world".into())))
        });
        registry
    }

    #[tokio::test]
    async fn typed_params_default_when_absent() {
        let registry = registry();
        assert_eq!(
            registry.call("test.greet", Value::Null).await.unwrap(),
            json!("hello world")
        );
        assert_eq!(
            registry
                .call("test.greet", json!({"name": "strata"}))
                .await
                .unwrap(),
            json!("hello strata")
        );
    }

    #[tokio::test]
    async fn bad_params_and_unknown_methods() {
        let registry = registry();
        let err = registry
            .call("test.greet", json!({"name": 3}))
            .await
            .unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
        let err = registry.call("test.nope", Value::Null).await.unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::METHOD_NOT_FOUND);
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn duplicate_names_panic() {
        let mut registry = registry();
        registry.register("test.greet", |_: Params| async { Ok::<_, RpcError>(()) });
    }
}

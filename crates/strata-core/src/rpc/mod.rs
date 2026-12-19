//! JSON-RPC method registry.
//!
//! Each feature module exposes a `register(&mut Registry, ...)` function that
//! adds its methods, named `<feature>.<verb>` (`project.open`,
//! `notification.list`, ...). main.rs calls every module's `register`; no
//! module edits another's methods. The connection handling, and the methods
//! that belong to the connection rather than a feature (`state.subscribe`),
//! live in [`server`].

pub mod server;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
pub use strata_ipc::RpcError;

pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Value, RpcError>> + Send>>;
type Handler = Arc<dyn Fn(Value) -> HandlerFuture + Send + Sync>;

#[derive(Default)]
pub struct Registry {
    methods: BTreeMap<String, Handler>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a method taking raw JSON params (`null` when absent).
    ///
    /// Panics if the name is taken: that is a programming error, caught the
    /// first time the daemon starts.
    pub fn register_raw<F, Fut>(&mut self, method: &str, handler: F)
    where
        F: Fn(Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value, RpcError>> + Send + 'static,
    {
        let previous = self.methods.insert(
            method.to_owned(),
            Arc::new(move |params| Box::pin(handler(params))),
        );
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
        self.register_raw(method, move |params: Value| {
            let handler = handler.clone();
            async move {
                let params = if params.is_null() {
                    Value::Object(Default::default())
                } else {
                    params
                };
                let params: P = serde_json::from_value(params)
                    .map_err(|e| RpcError::invalid_params(e.to_string()))?;
                let result = handler(params).await?;
                serde_json::to_value(result).map_err(|e| RpcError::internal(e.to_string()))
            }
        });
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let handler = self.methods.get(method).cloned().ok_or_else(|| {
            RpcError::new(
                strata_ipc::codes::METHOD_NOT_FOUND,
                format!("unknown method {method}"),
            )
        })?;
        handler(params).await
    }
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

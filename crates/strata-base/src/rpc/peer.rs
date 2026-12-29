//! The client at the other end of a connection, for methods that call back.
//!
//! Most clients only ask: they send requests and the daemon answers. A few
//! also take requests from the daemon over the same connection (the agent
//! host, which strata-core tells to spawn and prompt agents). A method
//! registered with [`Registry::register_peer`](super::Registry::register_peer)
//! is handed its connection's [`Peer`] and may keep it: [`Peer::request`]
//! sends a JSON-RPC request down the connection and waits for the client's
//! response, and [`Peer::closed`] resolves when the connection goes away.
//!
//! Requests from the daemon carry numeric ids of its own; they cannot be
//! confused with the client's, which travel the other way.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::Value;
use strata_ipc::{codes, Notification, Request, RpcError};
use tokio::sync::{mpsc, oneshot, watch};

pub struct Peer {
    /// Taken on close, so a peer kept by a feature does not hold the
    /// connection's writer open.
    tx: Mutex<Option<mpsc::Sender<String>>>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>,
    closed: watch::Sender<bool>,
}

impl Peer {
    pub fn new(tx: mpsc::Sender<String>) -> Self {
        Self {
            tx: Mutex::new(Some(tx)),
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            closed: watch::channel(false).0,
        }
    }

    /// A peer with no connection behind it: every request fails. For
    /// calling a method from a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn detached() -> Self {
        let (tx, _) = mpsc::channel(1);
        let peer = Self::new(tx);
        peer.close();
        peer
    }

    /// Sends `method` to the client and waits for its answer. Fails with an
    /// internal error once the connection is gone. No timeout of its own:
    /// callers bound the wait with theirs.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let Some(sender) = self.sender() else {
            return Err(gone());
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.lock().insert(id, tx);
        // Closed in between: nobody would ever answer.
        if self.is_closed() {
            self.lock().remove(&id);
            return Err(gone());
        }
        let request = Request {
            jsonrpc: "2.0".into(),
            id: Some(Value::from(id)),
            method: method.to_owned(),
            params,
        };
        let line =
            serde_json::to_string(&request).map_err(|e| RpcError::internal(e.to_string()))?;
        if sender.send(line).await.is_err() {
            self.lock().remove(&id);
            return Err(gone());
        }
        // The connection closing drops the sender.
        rx.await.unwrap_or_else(|_| Err(gone()))
    }

    /// Sends the client a notification (no answer expected), in order with
    /// everything else on the connection. Returns `false` once the
    /// connection is gone. For subscriptions a method keeps up on its own
    /// (an agent's messages), beside the state stream.
    pub async fn notify(&self, method: &str, params: Value) -> bool {
        let Some(sender) = self.sender() else {
            return false;
        };
        match serde_json::to_string(&Notification::new(method, params)) {
            Ok(line) => sender.send(line).await.is_ok(),
            Err(err) => {
                tracing::error!("cannot serialize a notification: {err}");
                false
            }
        }
    }

    /// Hands a response from the client to the request waiting for it. A
    /// response nobody waits for (a stale or made-up id) is dropped.
    pub fn resolve(&self, message: &Value) {
        let Some(id) = message.get("id").and_then(Value::as_u64) else {
            return;
        };
        let Some(waiter) = self.lock().remove(&id) else {
            return;
        };
        let result = match message.get("error") {
            Some(error) if !error.is_null() => Err(serde_json::from_value(error.clone())
                .unwrap_or_else(|_| {
                    RpcError::new(codes::INTERNAL_ERROR, format!("malformed error: {error}"))
                })),
            _ => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = waiter.send(result);
    }

    /// The connection ended: pending requests fail, `closed` resolves.
    pub fn close(&self) {
        self.closed.send_replace(true);
        self.tx.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.lock().clear();
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Resolves once the connection has ended.
    pub async fn closed(&self) {
        let mut rx = self.closed.subscribe();
        let _ = rx.wait_for(|closed| *closed).await;
    }

    fn sender(&self) -> Option<mpsc::Sender<String>> {
        self.tx.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn lock(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn gone() -> RpcError {
    RpcError::internal("the client's connection is closed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn requests_are_matched_to_responses() {
        let (tx, mut rx) = mpsc::channel(8);
        let peer = Arc::new(Peer::new(tx));
        let p = peer.clone();
        let call = tokio::spawn(async move { p.request("test.ask", json!({"q": 1})).await });
        let sent: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(sent["method"], "test.ask");
        assert_eq!(sent["params"], json!({"q": 1}));
        // A response for nobody is ignored.
        peer.resolve(&json!({"jsonrpc": "2.0", "id": 999, "result": 0}));
        peer.resolve(&json!({"jsonrpc": "2.0", "id": sent["id"], "result": "yes"}));
        assert_eq!(call.await.unwrap().unwrap(), json!("yes"));

        let p = peer.clone();
        let call = tokio::spawn(async move { p.request("test.ask", Value::Null).await });
        let sent: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        peer.resolve(&json!({"id": sent["id"], "error": {"code": -32001, "message": "no"}}));
        assert_eq!(call.await.unwrap().unwrap_err().code, codes::NOT_FOUND);
    }

    #[tokio::test]
    async fn closing_fails_what_is_pending_and_what_comes_after() {
        let (tx, mut rx) = mpsc::channel(8);
        let peer = Arc::new(Peer::new(tx));
        let p = peer.clone();
        let call = tokio::spawn(async move { p.request("test.ask", Value::Null).await });
        rx.recv().await.unwrap();
        peer.close();
        assert!(call.await.unwrap().is_err());
        assert!(peer.request("test.ask", Value::Null).await.is_err());
        // Resolves at once now.
        peer.closed().await;
        assert!(Peer::detached().is_closed());
    }
}

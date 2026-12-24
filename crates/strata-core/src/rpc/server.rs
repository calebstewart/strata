//! The unix socket server: newline-delimited JSON-RPC 2.0.
//!
//! Each connection gets a writer task fed by a channel, so responses (which
//! may finish out of order: requests run concurrently) and state-stream
//! notifications never interleave mid-line.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::{codes, Notification, Request, Response, RpcError};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

use super::{Peer, Registry};
use crate::state::StateHub;

/// Longest accepted request line. Requests are small; this only stops a
/// confused client from growing the buffer without bound.
const MAX_LINE: u64 = 1 << 20;

/// Binds the socket, creating its directory owner-only. A leftover socket
/// from a crashed daemon is replaced; a live one is an error, so two daemons
/// never fight over the path.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another strata-core is listening on {}", path.display()),
            ));
        }
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    // The directory already keeps others out; this is belt and braces for a
    // socket placed somewhere else with $STRATA_SOCKET.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Removes the socket file when dropped (on clean shutdown).
pub struct SocketGuard(pub PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn serve(listener: UnixListener, registry: Arc<Registry>, hub: Arc<StateHub>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(connection(stream, registry.clone(), hub.clone()));
            }
            Err(err) => {
                tracing::warn!("accept failed: {err}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct SubscribeParams {
    /// Only stream these parts. All of them when absent.
    parts: Option<Vec<String>>,
}

async fn connection(stream: UnixStream, registry: Arc<Registry>, hub: Arc<StateHub>) {
    let (read, mut write) = stream.into_split();
    let (tx, mut rx) = mpsc::channel::<String>(256);
    let peer = Arc::new(Peer::new(tx.clone()));

    let writer = tokio::spawn(async move {
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let mut reader = BufReader::new(read);
    let mut subscription: Option<JoinHandle<()>> = None;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut reader)
            .take(MAX_LINE)
            .read_until(b'\n', &mut buf)
            .await
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.last() != Some(&b'\n') && buf.len() as u64 >= MAX_LINE {
            send(
                &tx,
                &Response::err(
                    Value::Null,
                    RpcError::new(codes::INVALID_REQUEST, "request too long"),
                ),
            )
            .await;
            break;
        }
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }

        let request: Request = match serde_json::from_str::<Value>(text) {
            Err(err) => {
                let error = RpcError::new(codes::PARSE_ERROR, err.to_string());
                send(&tx, &Response::err(Value::Null, error)).await;
                continue;
            }
            Ok(value) => {
                // A response to a request the daemon sent this client (see
                // `Peer`).
                if value.get("method").is_none()
                    && (value.get("result").is_some() || value.get("error").is_some())
                {
                    peer.resolve(&value);
                    continue;
                }
                let id = value.get("id").cloned().unwrap_or(Value::Null);
                match serde_json::from_value(value) {
                    Ok(request) => request,
                    Err(err) => {
                        let error = RpcError::new(codes::INVALID_REQUEST, err.to_string());
                        send(&tx, &Response::err(id, error)).await;
                        continue;
                    }
                }
            }
        };

        match request.method.as_str() {
            "state.subscribe" => {
                let params: SubscribeParams = if request.params.is_null() {
                    SubscribeParams::default()
                } else {
                    match serde_json::from_value(request.params) {
                        Ok(params) => params,
                        Err(err) => {
                            reply(
                                &tx,
                                request.id,
                                Err(RpcError::invalid_params(err.to_string())),
                            )
                            .await;
                            continue;
                        }
                    }
                };
                // Resubscribing replaces the filter.
                if let Some(old) = subscription.take() {
                    old.abort();
                }
                let events = hub.events();
                let (updates, snapshot) = hub.subscribe();
                let result = snapshot.to_json(params.parts.as_deref());
                // The snapshot goes out before the stream task starts, so
                // the client always sees it first.
                reply(&tx, request.id, Ok(result)).await;
                subscription = Some(tokio::spawn(stream_state(
                    tx.clone(),
                    hub.clone(),
                    updates,
                    events,
                    snapshot.seq,
                    params.parts,
                )));
            }
            "state.unsubscribe" => {
                if let Some(old) = subscription.take() {
                    old.abort();
                }
                reply(&tx, request.id, Ok(Value::Null)).await;
            }
            _ => {
                let registry = registry.clone();
                let tx = tx.clone();
                let peer = peer.clone();
                tokio::spawn(async move {
                    let result = registry
                        .call_from(&request.method, request.params, peer)
                        .await;
                    if let Err(err) = &result {
                        tracing::debug!("{} failed: {err}", request.method);
                    }
                    reply(&tx, request.id, result).await;
                });
            }
        }
    }

    peer.close();
    if let Some(sub) = subscription {
        sub.abort();
    }
    drop(tx);
    let _ = writer.await;
}

async fn stream_state(
    tx: mpsc::Sender<String>,
    hub: Arc<StateHub>,
    mut updates: broadcast::Receiver<crate::state::Update>,
    mut events: broadcast::Receiver<crate::state::Event>,
    mut seen: u64,
    parts: Option<Vec<String>>,
) {
    let wanted = |part: &str| parts.as_ref().is_none_or(|p| p.iter().any(|n| n == part));
    loop {
        let update = tokio::select! {
            // Updates first: a part set before an event was emitted goes
            // out before it, so an event that names something new (the
            // project `agent.window.open` names as a project first opens)
            // finds it already in the client's state.
            biased;
            update = updates.recv() => update,
            // Events are not filtered by part: every subscriber gets all of
            // them. One that falls behind loses the oldest, and gets a
            // snapshot instead: parts reflect what events announce (the
            // `notifications` part lists the toasts up), so a client can
            // rebuild from it.
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        if !send(&tx, &Notification::new(event.method, event.params)).await {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!("a subscriber missed {n} events; resyncing it");
                        let snapshot = hub.snapshot();
                        seen = snapshot.seq;
                        let params = snapshot.to_json(parts.as_deref());
                        if !send(&tx, &Notification::new("state.snapshot", params)).await {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
                continue;
            }
        };
        match update {
            Ok(update) => {
                if update.seq <= seen {
                    continue;
                }
                seen = update.seq;
                if !wanted(&update.part) {
                    continue;
                }
                let params =
                    json!({ "seq": update.seq, "part": update.part, "value": update.value });
                if !send(&tx, &Notification::new("state.update", params)).await {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                // Too slow to keep up: start over from a full snapshot
                // rather than leave the client with a hole.
                let snapshot = hub.snapshot();
                seen = snapshot.seq;
                let params = snapshot.to_json(parts.as_deref());
                if !send(&tx, &Notification::new("state.snapshot", params)).await {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

async fn reply(tx: &mpsc::Sender<String>, id: Option<Value>, result: Result<Value, RpcError>) {
    // Requests without an id are notifications: JSON-RPC sends no response.
    let Some(id) = id else { return };
    let response = match result {
        Ok(value) => Response::ok(id, value),
        Err(err) => Response::err(id, err),
    };
    send(tx, &response).await;
}

async fn send<T: serde::Serialize>(tx: &mpsc::Sender<String>, message: &T) -> bool {
    match serde_json::to_string(message) {
        Ok(line) => tx.send(line).await.is_ok(),
        Err(err) => {
            tracing::error!("cannot serialize a message: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncBufReadExt;

    async fn start() -> (tempfile::TempDir, PathBuf, Arc<StateHub>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("strata").join("core.sock");
        let listener = bind(&path).unwrap();
        let hub = Arc::new(StateHub::new());
        hub.set("core", json!({"version": "test"}));
        let mut registry = Registry::new();
        registry.register("test.echo", |p: Value| async move { Ok::<_, RpcError>(p) });
        // Asks the caller a question of its own and returns the answer.
        registry.register_peer("test.ask_back", |_: Value, peer: Arc<Peer>| async move {
            peer.request("test.question", json!({"q": "name?"})).await
        });
        tokio::spawn(serve(listener, Arc::new(registry), hub.clone()));
        (dir, path, hub)
    }

    struct Conn {
        lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
        write: tokio::net::unix::OwnedWriteHalf,
    }

    impl Conn {
        async fn open(path: &Path) -> Self {
            let (read, write) = UnixStream::connect(path).await.unwrap().into_split();
            Self {
                lines: BufReader::new(read).lines(),
                write,
            }
        }

        async fn send(&mut self, line: &str) {
            self.write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }

        async fn recv(&mut self) -> Value {
            let line =
                tokio::time::timeout(std::time::Duration::from_secs(5), self.lines.next_line())
                    .await
                    .expect("timed out")
                    .unwrap()
                    .expect("connection closed");
            serde_json::from_str(&line).unwrap()
        }
    }

    #[tokio::test]
    async fn socket_is_owner_only() {
        let (_dir, path, _) = start().await;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(mode(&path), 0o600);
        // A second daemon must not steal a live socket.
        assert_eq!(bind(&path).unwrap_err().kind(), io::ErrorKind::AddrInUse);
    }

    #[tokio::test]
    async fn requests_and_errors() {
        let (_dir, path, _) = start().await;
        let mut conn = Conn::open(&path).await;
        conn.send(r#"{"jsonrpc":"2.0","id":1,"method":"test.echo","params":{"a":1}}"#)
            .await;
        assert_eq!(
            conn.recv().await,
            json!({"jsonrpc":"2.0","id":1,"result":{"a":1}})
        );
        conn.send("not json").await;
        assert_eq!(
            conn.recv().await["error"]["code"],
            json!(codes::PARSE_ERROR)
        );
        conn.send(r#"{"jsonrpc":"2.0","id":"x","method":"nope"}"#)
            .await;
        let response = conn.recv().await;
        assert_eq!(response["id"], json!("x"));
        assert_eq!(response["error"]["code"], json!(codes::METHOD_NOT_FOUND));
    }

    #[tokio::test]
    async fn state_stream() {
        let (_dir, path, hub) = start().await;
        let mut conn = Conn::open(&path).await;
        // A misspelt filter is an error, not a subscription to everything.
        conn.send(
            r#"{"jsonrpc":"2.0","id":0,"method":"state.subscribe","params":{"part":["projects"]}}"#,
        )
        .await;
        assert_eq!(
            conn.recv().await["error"]["code"],
            json!(codes::INVALID_PARAMS)
        );
        conn.send(r#"{"jsonrpc":"2.0","id":1,"method":"state.subscribe","params":{"parts":["projects"]}}"#).await;
        let snapshot = conn.recv().await;
        assert_eq!(snapshot["result"], json!({"seq": 1, "state": {}}));

        hub.set("core", json!({"version": "other"}));
        hub.set("projects", json!([{"id": 1}]));
        let update = conn.recv().await;
        assert_eq!(update["method"], json!("state.update"));
        assert_eq!(
            update["params"],
            json!({"seq": 3, "part": "projects", "value": [{"id": 1}]})
        );

        // Events reach subscribers whatever their part filter.
        hub.emit("test.toast", json!({"id": 7}));
        assert_eq!(
            conn.recv().await,
            json!({"jsonrpc": "2.0", "method": "test.toast", "params": {"id": 7}})
        );
    }

    #[tokio::test]
    async fn a_subscriber_that_misses_events_is_resynced() {
        let (_dir, path, hub) = start().await;
        let mut conn = Conn::open(&path).await;
        conn.send(r#"{"jsonrpc":"2.0","id":1,"method":"state.subscribe"}"#)
            .await;
        conn.recv().await;
        // Without yielding, so the connection cannot keep up.
        for id in 0..1000 {
            hub.emit("test.toast", json!({"id": id}));
        }
        hub.set("core", json!({"after": true}));
        let mut resynced = false;
        loop {
            let message = conn.recv().await;
            match message["method"].as_str() {
                Some("state.snapshot") => {
                    assert_eq!(message["params"]["state"]["core"], json!({"after": true}));
                    resynced = true;
                }
                Some("test.toast") if message["params"]["id"] == json!(999) => break,
                _ => {}
            }
        }
        assert!(resynced);
    }

    #[tokio::test]
    async fn the_daemon_can_call_a_client_back() {
        let (_dir, path, _) = start().await;
        let mut conn = Conn::open(&path).await;
        conn.send(r#"{"jsonrpc":"2.0","id":"a","method":"test.ask_back"}"#)
            .await;
        let question = conn.recv().await;
        assert_eq!(question["method"], json!("test.question"));
        assert_eq!(question["params"], json!({"q": "name?"}));
        let answer = json!({"jsonrpc": "2.0", "id": question["id"], "result": "strata"});
        conn.send(&answer.to_string()).await;
        assert_eq!(
            conn.recv().await,
            json!({"jsonrpc": "2.0", "id": "a", "result": "strata"})
        );
        // An error answer reaches the method as an error.
        conn.send(r#"{"jsonrpc":"2.0","id":"b","method":"test.ask_back"}"#)
            .await;
        let question = conn.recv().await;
        let answer = json!({"jsonrpc": "2.0", "id": question["id"], "error": {"code": -32001, "message": "no"}});
        conn.send(&answer.to_string()).await;
        let reply = conn.recv().await;
        assert_eq!(reply["id"], json!("b"));
        assert_eq!(reply["error"]["code"], json!(codes::NOT_FOUND));
    }
}

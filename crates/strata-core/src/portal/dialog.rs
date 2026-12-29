//! Portal dialogs, shown by the shell.
//!
//! An interface that needs the user asks with [`Dialogs::ask`]. The dialog
//! goes into the `portalDialogs` part, where it stays until it is answered
//! or its call ends (the frontend closed the request, or the call was
//! dropped), so a shell that restarts meanwhile shows it again. The shell
//! takes a dialog with `portal.dialog.shown` (on screen, or held back:
//! behind another card, under the lock, while the palette is in use), says
//! when its card is on screen with `portal.dialog.visible`, and answers
//! with `portal.dialog.answer`; the first answer wins.
//!
//! A dialog no shell takes within [`SHOWN_TIMEOUT`] is answered 2 (no
//! shell running, one that does not know the dialog's `kind` and did not
//! answer 2 itself, or one whose card failed to load), so the app is not
//! left waiting. A dialog is taken only while a client that took it is
//! connected: once the last one is gone (the shell stopped or crashed), the
//! timeout starts again, and a shell that comes back takes it again.
//!
//! **Placement.** The frontend names the app's window as
//! `wayland:<xdg-foreign handle>`; a layer surface cannot be transient for
//! it, and the handle leads back to no Hyprland window. So a dialog is
//! centred on a monitor instead, picked here ([`Placer`]): the one showing
//! the most recently focused window whose class is the app's id, else the
//! focused monitor (a host app the frontend cannot identify has no app id).

#![allow(dead_code)] // The interfaces to come ask; the tests do now.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::{mpsc, oneshot};

use crate::rpc::{Peer, Registry};
use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long the shell has to take a dialog, when it is listed and again
/// when the last client that took it is gone.
pub const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Picks the monitor a dialog for an app is centred on.
pub trait Placer: Send + Sync {
    /// `app_id` may be empty. `None` leaves it to the shell (the focused
    /// screen).
    fn monitor<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, Option<String>>;
}

/// What an interface asks.
#[derive(Debug, Clone)]
pub struct Ask {
    /// Which dialog: the interface's own name for it (`access`, ...).
    pub kind: String,
    /// The app's id as the frontend passes it; empty for a host app it
    /// cannot identify.
    pub app_id: String,
    /// The frontend's `parent_window`, `wayland:<handle>` or empty.
    pub parent: String,
    /// The dialog's content, per kind.
    pub body: Value,
}

/// What the shell answered: the portal response code and the kind's
/// results, which the interface turns into its `a{sv}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub response: u32,
    pub results: Map<String, Value>,
}

impl Answer {
    pub fn other() -> Self {
        Self {
            response: 2,
            results: Map::new(),
        }
    }
}

/// One dialog in the part.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    id: u64,
    kind: String,
    app_id: String,
    parent: String,
    monitor: Option<String>,
    /// Unix milliseconds.
    since: u64,
    body: Value,
}

struct Pending {
    view: View,
    /// The clients that take the dialog, to the call waiting on it.
    takers: mpsc::UnboundedSender<Arc<Peer>>,
    /// Whether a client has its card on screen (`portal.dialog.visible`).
    visible: bool,
    answer: Option<oneshot::Sender<Answer>>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    pending: BTreeMap<u64, Pending>,
}

pub struct Dialogs {
    hub: Arc<StateHub>,
    placer: Arc<dyn Placer>,
    inner: Mutex<Inner>,
}

/// Takes the dialog out of the part however `ask` ends, the frontend's
/// `Close` dropping it included.
struct Guard<'a> {
    dialogs: &'a Dialogs,
    id: u64,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let mut inner = self.dialogs.lock();
        if inner.pending.remove(&self.id).is_some() {
            self.dialogs.publish(&inner);
        }
    }
}

impl Dialogs {
    pub fn new(hub: Arc<StateHub>, placer: Arc<dyn Placer>) -> Arc<Self> {
        let dialogs = Arc::new(Self {
            hub,
            placer,
            inner: Mutex::new(Inner::default()),
        });
        dialogs.publish(&dialogs.lock());
        dialogs
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        let list: Vec<&View> = inner.pending.values().map(|p| &p.view).collect();
        self.hub.set("portalDialogs", json!(list));
    }

    /// Shows a dialog and waits for its answer (see the module docs).
    /// Dropping the future takes the dialog down.
    pub async fn ask(&self, ask: Ask) -> Answer {
        self.ask_with(ask, |_| {}).await
    }

    /// As [`Self::ask`], calling `listed` with the dialog's id once it is in
    /// the part, so the caller can [`Self::update`] it meanwhile.
    pub async fn ask_with(&self, ask: Ask, listed: impl FnOnce(u64) + Send) -> Answer {
        self.ask_watched(ask, listed, || {}).await
    }

    /// As [`Self::ask_with`], calling `on_shown` once a shell takes the
    /// dialog (not when it never does). A shell that takes it and then goes
    /// away leaves it to the timeout again: the answer is then 2, after
    /// `on_shown`.
    pub async fn ask_watched(
        &self,
        ask: Ask,
        listed: impl FnOnce(u64) + Send,
        on_shown: impl FnOnce() + Send,
    ) -> Answer {
        let monitor = self.placer.monitor(&ask.app_id).await;
        let (takers_tx, mut takers_rx) = mpsc::unbounded_channel();
        let (answer_tx, mut answer_rx) = oneshot::channel();
        let id = {
            let mut inner = self.lock();
            inner.next += 1;
            let id = inner.next;
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            inner.pending.insert(
                id,
                Pending {
                    view: View {
                        id,
                        kind: ask.kind,
                        app_id: ask.app_id,
                        parent: ask.parent,
                        monitor,
                        since,
                        body: ask.body,
                    },
                    takers: takers_tx,
                    visible: false,
                    answer: Some(answer_tx),
                },
            );
            self.publish(&inner);
            id
        };
        let _guard = Guard { dialogs: self, id };
        listed(id);
        let mut on_shown = Some(on_shown);
        let mut takers: Vec<Arc<Peer>> = Vec::new();
        // When the timeout ends, while nobody has the dialog.
        let mut deadline = Some(tokio::time::Instant::now() + SHOWN_TIMEOUT);
        loop {
            takers.retain(|p| !p.is_closed());
            if takers.is_empty() && deadline.is_none() {
                tracing::warn!("portal: the shell showing dialog {id} went away");
                deadline = Some(tokio::time::Instant::now() + SHOWN_TIMEOUT);
            }
            if !takers.is_empty() {
                deadline = None;
                if let Some(f) = on_shown.take() {
                    f();
                }
            }
            // Waits on the oldest taker: once it is gone, the loop looks at
            // the others (a closed one is dropped there).
            let first = takers.first().cloned();
            tokio::select! {
                answer = &mut answer_rx => return answer.unwrap_or_else(|_| Answer::other()),
                Some(peer) = takers_rx.recv() => {
                    if !takers.iter().any(|p| Arc::ptr_eq(p, &peer)) {
                        takers.push(peer);
                    }
                }
                () = async { first.as_ref().unwrap().closed().await }, if first.is_some() => {}
                () = async { tokio::time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                    tracing::warn!("portal: no shell showed dialog {id}; answering 2");
                    return Answer::other();
                }
            }
        }
    }

    /// Replaces dialog `id`'s body (its call's content changed while it
    /// waits). False when it is gone.
    pub fn update(&self, id: u64, body: Value) -> bool {
        let mut inner = self.lock();
        let Some(pending) = inner.pending.get_mut(&id) else {
            return false;
        };
        pending.view.body = body;
        self.publish(&inner);
        true
    }

    /// `peer` takes dialog `id`: it shows it, or holds it back. It stays
    /// taken while `peer` is connected.
    pub fn take(&self, id: u64, peer: Arc<Peer>) -> Result<(), RpcError> {
        let inner = self.lock();
        let pending = inner.pending.get(&id).ok_or_else(|| not_found(id))?;
        let _ = pending.takers.send(peer);
        Ok(())
    }

    /// `peer` has dialog `id`'s card on screen, or no longer. On screen
    /// takes it too (it may come before `shown`); going out of sight does
    /// not give it up.
    pub fn visible(&self, id: u64, visible: bool, peer: Arc<Peer>) -> Result<(), RpcError> {
        let mut inner = self.lock();
        let pending = inner.pending.get_mut(&id).ok_or_else(|| not_found(id))?;
        pending.visible = visible;
        if visible {
            let _ = pending.takers.send(peer);
        }
        Ok(())
    }

    /// Whether dialog `id`'s card is on screen.
    pub fn is_visible(&self, id: u64) -> bool {
        self.lock().pending.get(&id).is_some_and(|p| p.visible)
    }

    /// A shell that never goes away takes dialog `id`.
    #[cfg(test)]
    pub fn shown(&self, id: u64) -> Result<(), RpcError> {
        self.take(id, open_peer())
    }

    /// Answers dialog `id`. False when it was answered already or is gone:
    /// the first answer wins.
    pub fn answer(
        &self,
        id: u64,
        response: u32,
        results: Map<String, Value>,
    ) -> Result<bool, RpcError> {
        if response > 2 {
            return Err(RpcError::invalid_params(
                "response is 0 (done), 1 (cancelled) or 2 (other)",
            ));
        }
        let mut inner = self.lock();
        let Some(mut pending) = inner.pending.remove(&id) else {
            return Ok(false);
        };
        self.publish(&inner);
        let Some(tx) = pending.answer.take() else {
            return Ok(false);
        };
        Ok(tx.send(Answer { response, results }).is_ok())
    }
}

/// A client whose connection stays open for the test's length.
#[cfg(test)]
pub(crate) fn open_peer() -> Arc<Peer> {
    let (tx, rx) = mpsc::channel(1);
    std::mem::forget(rx);
    Arc::new(Peer::new(tx))
}

fn not_found(id: u64) -> RpcError {
    RpcError::new(codes::NOT_FOUND, format!("no portal dialog {id}"))
}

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
struct AnswerParams {
    id: u64,
    response: u32,
    #[serde(default)]
    results: Map<String, Value>,
}

pub fn register(registry: &mut Registry, dialogs: Arc<Dialogs>) {
    let d = dialogs.clone();
    registry.register_peer("portal.dialog.shown", move |p: IdParams, peer| {
        let d = d.clone();
        async move {
            d.take(p.id, peer)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
    let d = dialogs.clone();
    registry.register_peer("portal.dialog.visible", move |p: VisibleParams, peer| {
        let d = d.clone();
        async move {
            d.visible(p.id, p.visible, peer)?;
            Ok::<Value, RpcError>(Value::Null)
        }
    });
    registry.register("portal.dialog.answer", move |p: AnswerParams| {
        let d = dialogs.clone();
        async move {
            let answered = d.answer(p.id, p.response, p.results)?;
            Ok::<Value, RpcError>(json!({ "answered": answered }))
        }
    });
}

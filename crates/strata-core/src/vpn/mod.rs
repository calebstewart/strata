//! VPN (#255): NetworkManager's saved VPN and WireGuard connections, for the
//! shade's VPN tile, brought up and down on request.
//!
//! Only saved connections: they hold their own secrets, or NetworkManager
//! asks its secret agents (strata's, crate::secrets, asks in the palette).
//! One that needs a password nobody gives fails, and the connection says
//! why ("needs a password"). NetworkManager's polkit action
//! (`network-control`) allows the active session, which a user service is
//! counted in, so no extra privilege is needed.
//!
//! [`dbus`] follows NetworkManager on the system bus; this keeps what it
//! read, what strata asked for, and why the last attempt on each connection
//! failed. Publishes the `vpn` part; `vpn.up` and `vpn.down` change it
//! (docs/protocol.md).

pub mod dbus;
pub mod rpc;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::Mutex;

use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "vpn";

/// A saved VPN or WireGuard connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub uuid: String,
    pub name: String,
    /// What it is, for people: "WireGuard", "OpenVPN", or "VPN" for a
    /// plugin strata does not know.
    pub kind: String,
    /// When it was last up, in seconds since the epoch; 0 for never.
    pub last_used: u64,
    /// Its settings object, which `ActivateConnection` takes.
    pub path: String,
}

/// An active connection's state (NetworkManager's
/// `NMActiveConnectionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Activating,
    Activated,
    Deactivating,
    /// Gone (or NetworkManager's "unknown").
    Off,
}

impl State {
    pub fn from_nm(state: u32) -> Self {
        match state {
            1 => Self::Activating,
            2 => Self::Activated,
            3 => Self::Deactivating,
            _ => Self::Off,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Activating => "activating",
            Self::Activated => "activated",
            Self::Deactivating => "deactivating",
            Self::Off => "off",
        }
    }
}

/// A connection that is up or on its way, by its active connection object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Active {
    pub path: String,
    pub uuid: String,
    pub state: State,
}

/// What the follower read: every saved VPN, and the active connections.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    pub saved: Vec<Saved>,
    pub active: Vec<Active>,
}

type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// NetworkManager's calls (the system bus in the daemon, a fake in tests).
pub trait Backend: Send + Sync {
    /// Brings up the saved connection at `path`; the active connection's
    /// path.
    fn activate(&self, path: &str) -> Reply<'_, String>;
    /// Takes down the active connection at `path`.
    fn deactivate(&self, path: &str) -> Reply<'_, ()>;
}

/// The follower and the service share one bus handle.
impl<T: Backend> Backend for Arc<T> {
    fn activate(&self, path: &str) -> Reply<'_, String> {
        (**self).activate(path)
    }

    fn deactivate(&self, path: &str) -> Reply<'_, ()> {
        (**self).deactivate(path)
    }
}

/// A call strata is waiting on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Up,
    Down,
}

/// An active connection strata knows of, so its end can be put down to
/// the right saved one: the object is gone by the time it says why.
#[derive(Debug, Clone)]
struct Tracked {
    uuid: String,
    state: State,
    /// Readings since strata brought it up that did not list it.
    misses: u8,
}

/// Readings that may leave out a connection strata just brought up (one
/// taken before the call, say) before it is taken to have failed unseen.
const MISSES: u8 = 2;

/// How many ends of active connections not known yet are kept, for
/// `vpn.up` to claim: NetworkManager can end one before its call returns.
const UNCLAIMED: usize = 16;

#[derive(Default)]
struct Inner {
    /// None while NetworkManager is not running.
    reading: Option<Reading>,
    pending: HashMap<String, Pending>,
    /// Why the last attempt on each connection failed, by uuid.
    errors: HashMap<String, String>,
    tracked: HashMap<String, Tracked>,
    /// Ends of active connections strata did not know of, with the
    /// reason, newest last.
    unclaimed: VecDeque<(String, u32)>,
}

impl Inner {
    fn state_of(&self, uuid: &str) -> State {
        self.reading
            .as_ref()
            .and_then(|r| r.active.iter().find(|a| a.uuid == uuid))
            .map_or(State::Off, |a| a.state)
    }

    fn to_json(&self) -> Value {
        let Some(reading) = &self.reading else {
            return json!({"networkManager": false, "connections": []});
        };
        let mut saved: Vec<&Saved> = reading.saved.iter().collect();
        saved.sort_by(|a, b| a.name.cmp(&b.name).then(a.uuid.cmp(&b.uuid)));
        json!({
            "networkManager": true,
            "connections": saved.iter().map(|s| json!({
                "uuid": s.uuid,
                "name": s.name,
                "kind": s.kind,
                "state": self.state_of(&s.uuid).name(),
                "lastUsed": s.last_used,
                "pending": match self.pending.get(&s.uuid) {
                    Some(Pending::Up) => "up",
                    Some(Pending::Down) => "down",
                    None => "",
                },
                "error": self.errors.get(&s.uuid).cloned().unwrap_or_default(),
            })).collect::<Vec<_>>(),
        })
    }
}

pub struct VpnService {
    hub: Arc<StateHub>,
    backend: Box<dyn Backend>,
    inner: Mutex<Inner>,
}

impl VpnService {
    pub fn new(hub: Arc<StateHub>, backend: Box<dyn Backend>) -> Arc<Self> {
        let inner = Inner::default();
        hub.set(PART, inner.to_json());
        Arc::new(Self {
            hub,
            backend,
            inner: Mutex::new(inner),
        })
    }

    pub async fn get(&self) -> Value {
        self.inner.lock().await.to_json()
    }

    /// What NetworkManager has now (None: it is not running).
    pub async fn set_reading(&self, reading: Option<Reading>) {
        let mut inner = self.inner.lock().await;
        match &reading {
            Some(r) => {
                // Forget the ones gone without a word. One strata just
                // brought up may not be listed yet: it gets a reading or
                // two, then counts as failed.
                let mut unseen = Vec::new();
                inner.tracked.retain(|path, t| {
                    if r.active.iter().any(|a| a.path == *path) || t.state != State::Activating {
                        return false;
                    }
                    t.misses += 1;
                    if t.misses < MISSES {
                        return true;
                    }
                    unseen.push(t.uuid.clone());
                    false
                });
                for uuid in unseen {
                    if !r.active.iter().any(|a| a.uuid == uuid) {
                        inner
                            .errors
                            .entry(uuid)
                            .or_insert_with(|| "couldn't connect".to_owned());
                    }
                }
                for a in &r.active {
                    inner.tracked.insert(
                        a.path.clone(),
                        Tracked {
                            uuid: a.uuid.clone(),
                            state: a.state,
                            misses: 0,
                        },
                    );
                    // Up: its error is over.
                    if a.state == State::Activated {
                        inner.errors.remove(&a.uuid);
                    }
                }
                // Errors and pending calls for connections no longer saved.
                let saved: Vec<&str> = r.saved.iter().map(|s| s.uuid.as_str()).collect();
                inner
                    .errors
                    .retain(|uuid, _| saved.contains(&uuid.as_str()));
            }
            None => {
                inner.tracked.clear();
            }
        }
        inner.reading = reading;
        self.publish(&inner);
    }

    /// An active connection changed state, with NetworkManager's reason
    /// (`NMActiveConnectionStateReason`). Its end, unless asked for, is put
    /// down as the connection's error.
    pub async fn active_changed(&self, path: &str, state: u32, reason: u32) {
        let mut inner = self.inner.lock().await;
        let state = State::from_nm(state);
        let Some(tracked) = inner.tracked.get(path).cloned() else {
            // Perhaps one `vpn.up` has yet to hear of.
            if state == State::Off {
                inner.unclaimed.push_back((path.to_owned(), reason));
                if inner.unclaimed.len() > UNCLAIMED {
                    inner.unclaimed.pop_front();
                }
            }
            return;
        };
        if state != State::Off {
            inner.tracked.insert(
                path.to_owned(),
                Tracked {
                    uuid: tracked.uuid,
                    state,
                    misses: 0,
                },
            );
            return;
        }
        inner.tracked.remove(path);
        ended(&mut inner, path, &tracked.uuid, tracked.state, reason);
        self.publish(&inner);
    }

    /// Brings up a saved connection. Nothing to do for one already up or
    /// on its way.
    pub async fn up(&self, uuid: &str) -> Result<Value, RpcError> {
        let mut inner = self.inner.lock().await;
        let saved = find(&inner, uuid)?;
        if inner.state_of(uuid) != State::Off || inner.pending.contains_key(uuid) {
            return Ok(inner.to_json());
        }
        inner.errors.remove(uuid);
        inner.pending.insert(uuid.to_owned(), Pending::Up);
        self.publish(&inner);
        // Unlocked for the call: polkit may take its time, and the
        // follower keeps reading meanwhile.
        drop(inner);
        let result = self.backend.activate(&saved.path).await;
        let mut inner = self.inner.lock().await;
        inner.pending.remove(uuid);
        // Over before the call returned: NetworkManager can end it first.
        let early = match &result {
            Ok(path) => claim(&mut inner, path).map(|reason| (path.clone(), reason)),
            Err(_) => None,
        };
        let reply = match (result, early) {
            (Ok(_), Some((path, reason))) => {
                ended(&mut inner, &path, uuid, State::Activating, reason);
                Ok(())
            }
            (Ok(path), None) => {
                tracing::info!("vpn up: {}", saved.name);
                // The follower may have seen it come up already.
                inner.tracked.entry(path.clone()).or_insert(Tracked {
                    uuid: uuid.to_owned(),
                    state: State::Activating,
                    misses: 0,
                });
                // NetworkManager's change notice follows; until then, show
                // it on its way.
                if let Some(r) = &mut inner.reading {
                    if !r.active.iter().any(|a| a.path == path) {
                        r.active.push(Active {
                            path,
                            uuid: uuid.to_owned(),
                            state: State::Activating,
                        });
                    }
                }
                Ok(())
            }
            (Err(err), _) => {
                tracing::warn!("vpn {} refused: {err}", saved.name);
                inner
                    .errors
                    .insert(uuid.to_owned(), call_text(&err).to_owned());
                Err(RpcError::internal(format!("NetworkManager refused: {err}")))
            }
        };
        self.publish(&inner);
        reply.map(|()| inner.to_json())
    }

    /// Takes a connection down. Nothing to do for one that is not up.
    pub async fn down(&self, uuid: &str) -> Result<Value, RpcError> {
        let mut inner = self.inner.lock().await;
        let saved = find(&inner, uuid)?;
        let active = inner
            .reading
            .as_ref()
            .and_then(|r| r.active.iter().find(|a| a.uuid == uuid))
            .filter(|a| a.state != State::Deactivating)
            .map(|a| a.path.clone());
        let Some(path) = active else {
            return Ok(inner.to_json());
        };
        if inner.pending.contains_key(uuid) {
            return Ok(inner.to_json());
        }
        inner.errors.remove(uuid);
        inner.pending.insert(uuid.to_owned(), Pending::Down);
        self.publish(&inner);
        drop(inner);
        let result = self.backend.deactivate(&path).await;
        let mut inner = self.inner.lock().await;
        inner.pending.remove(uuid);
        let reply = match result {
            Ok(()) => {
                tracing::info!("vpn down: {}", saved.name);
                if let Some(r) = &mut inner.reading {
                    for a in r.active.iter_mut().filter(|a| a.path == path) {
                        a.state = State::Deactivating;
                    }
                }
                Ok(())
            }
            Err(err) => {
                tracing::warn!("vpn {} would not go down: {err}", saved.name);
                inner
                    .errors
                    .insert(uuid.to_owned(), call_text(&err).to_owned());
                Err(RpcError::internal(format!("NetworkManager refused: {err}")))
            }
        };
        self.publish(&inner);
        reply.map(|()| inner.to_json())
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(PART, inner.to_json());
    }
}

/// Takes the reason an active connection strata did not know of ended,
/// if it has.
fn claim(inner: &mut Inner, path: &str) -> Option<u32> {
    let i = inner.unclaimed.iter().position(|(p, _)| p == path)?;
    inner.unclaimed.remove(i).map(|(_, reason)| reason)
}

/// Puts an active connection's end down to its saved one: the reason, or
/// no error for an end that is no failure.
fn ended(inner: &mut Inner, path: &str, uuid: &str, was: State, reason: u32) {
    match end_text(was, reason) {
        Some(e) => {
            tracing::info!("vpn {uuid}: {e} (reason {reason})");
            inner.errors.insert(uuid.to_owned(), e.to_owned());
        }
        None => {
            inner.errors.remove(uuid);
        }
    }
    if let Some(r) = &mut inner.reading {
        r.active.retain(|a| a.path != path);
    }
}

fn find(inner: &Inner, uuid: &str) -> Result<Saved, RpcError> {
    let Some(reading) = &inner.reading else {
        return Err(RpcError::internal("NetworkManager is not running"));
    };
    reading
        .saved
        .iter()
        .find(|s| s.uuid == uuid)
        .cloned()
        .ok_or_else(|| RpcError::invalid_params(format!("no saved VPN `{uuid}`")))
}

/// Why a connection ended, from the state it was in and NetworkManager's
/// reason, or None for an end that is no failure (asked for, or the
/// connection deleted).
pub fn end_text(was: State, reason: u32) -> Option<&'static str> {
    // 2: user disconnected, 11: connection removed.
    if reason == 2 || reason == 11 {
        return None;
    }
    if was != State::Activating {
        // Up, then gone: lost, unless NetworkManager gave no reason.
        return (reason > 1).then_some("connection lost");
    }
    Some(match reason {
        6 | 7 => "no answer",
        8 => "plugin failed to start",
        9 => "needs a password",
        10 => "login failed",
        12 => "needs another connection",
        _ => "couldn't connect",
    })
}

/// A refused call's error, for people.
pub fn call_text(err: &str) -> &'static str {
    let lower = err.to_lowercase();
    if lower.contains("permissiondenied") || lower.contains("not authorized") {
        "not allowed"
    } else if lower.contains("secret") {
        "needs a password"
    } else if lower.contains("not installed") || lower.contains("plugin") {
        "plugin not installed"
    } else {
        "couldn't connect"
    }
}

/// A VPN plugin's name for people, from its `vpn.service-type`
/// ("org.freedesktop.NetworkManager.openvpn").
pub fn plugin_kind(service: &str) -> &'static str {
    match service.rsplit('.').next().unwrap_or_default() {
        "openvpn" => "OpenVPN",
        "openconnect" => "OpenConnect",
        "vpnc" => "Cisco VPN",
        "l2tp" => "L2TP",
        "pptp" => "PPTP",
        "strongswan" => "strongSwan",
        "libreswan" => "Libreswan",
        "fortisslvpn" => "Fortinet",
        "sstp" => "SSTP",
        "wireguard" => "WireGuard",
        "ssh" => "SSH",
        _ => "VPN",
    }
}

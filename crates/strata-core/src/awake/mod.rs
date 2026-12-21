//! Keep awake: a manual switch that holds off the idle chain (lock, screens
//! off, suspend) until it is turned off or its time runs out.
//!
//! While it is on and the session is unlocked, the daemon holds a logind
//! `idle` block inhibitor, which hypridle honours. While the session is
//! locked it holds none, so hypridle turns the screens off as usual; the
//! suspend listener's `condition_cmd` (`strata awake check`, nix/hm/idle.nix)
//! keeps the machine up instead, and retries, so a keep awake that runs out
//! behind the lock suspends within a minute. Locking never turns keep awake
//! off.
//!
//! Nothing is persisted: the inhibitor is a file descriptor, so a crash or
//! the session ending releases it, and a restarted daemon starts with keep
//! awake off. The timer lives here too, so it runs out even with the shell
//! down.
//!
//! Publishes the `awake` part; `awake.set` turns it on or off
//! (docs/protocol.md).

pub mod rpc;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::Mutex;

use crate::logind::Held;
use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "awake";

/// The longest a timed keep awake may run: a week.
pub const MAX_MINUTES: u32 = 7 * 24 * 60;

/// Takes the idle inhibitor (logind's in the daemon, a fake in tests).
pub trait Inhibitor: Send + Sync {
    fn take(&self) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>>;
}

pub struct Awake {
    hub: Arc<StateHub>,
    inhibitor: Box<dyn Inhibitor>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    on: bool,
    /// When a timed keep awake runs out (unix ms), or none until turned off.
    until: Option<i64>,
    /// How long it was turned on for, or none until turned off.
    minutes: Option<u32>,
    locked: bool,
    held: Option<Held>,
    /// Why logind last refused the inhibitor; cleared once it is taken or
    /// no longer wanted.
    error: Option<String>,
    /// Bumped on every switch, so a timer from an earlier one does nothing.
    generation: u64,
}

impl Inner {
    fn to_json(&self) -> Value {
        json!({
            "on": self.on,
            "until": self.until,
            "minutes": self.minutes,
            "locked": self.locked,
            "inhibiting": self.held.is_some(),
            "error": self.error,
        })
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Awake {
    pub fn new(hub: Arc<StateHub>, inhibitor: Box<dyn Inhibitor>) -> Arc<Self> {
        let awake = Arc::new(Self {
            hub,
            inhibitor,
            inner: Mutex::new(Inner::default()),
        });
        awake.hub.set(PART, Inner::default().to_json());
        awake
    }

    /// The part's current value.
    pub async fn get(&self) -> Value {
        self.inner.lock().await.to_json()
    }

    /// Turns keep awake on, for `minutes` or until turned off, or off.
    /// Turning it on again restarts the clock from now. Fails, leaving it
    /// off, if the inhibitor cannot be taken.
    pub async fn set(self: &Arc<Self>, on: bool, minutes: Option<u32>) -> Result<Value, RpcError> {
        if let Some(m) = minutes {
            if !on {
                return Err(RpcError::invalid_params(
                    "`minutes` only goes with `on: true`",
                ));
            }
            if m == 0 || m > MAX_MINUTES {
                return Err(RpcError::invalid_params(format!(
                    "`minutes` must be 1 to {MAX_MINUTES}"
                )));
            }
        }
        let mut inner = self.inner.lock().await;
        inner.generation += 1;
        inner.on = on;
        inner.until = minutes.map(|m| now_ms() + i64::from(m) * 60_000);
        inner.minutes = minutes;
        self.reconcile(&mut inner).await;
        if let Some(err) = inner.error.clone() {
            inner.on = false;
            inner.until = None;
            inner.minutes = None;
            self.publish(&inner);
            return Err(RpcError::internal(format!(
                "logind refused the idle inhibitor: {err}"
            )));
        }
        tracing::info!(
            "keep awake {}",
            match (on, minutes) {
                (false, _) => "off".to_owned(),
                (true, None) => "on until turned off".to_owned(),
                (true, Some(m)) => format!("on for {m} min"),
            }
        );
        if let Some(m) = minutes {
            let generation = inner.generation;
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(u64::from(m) * 60)).await;
                this.expire(generation).await;
            });
        }
        self.publish(&inner);
        Ok(inner.to_json())
    }

    /// The session's lock state: while locked, the inhibitor is let go.
    pub async fn set_locked(self: Arc<Self>, locked: bool) {
        let mut inner = self.inner.lock().await;
        if inner.locked == locked {
            return;
        }
        inner.locked = locked;
        self.reconcile(&mut inner).await;
        self.publish(&inner);
    }

    async fn expire(&self, generation: u64) {
        let mut inner = self.inner.lock().await;
        if inner.generation != generation || !inner.on {
            return;
        }
        tracing::info!("keep awake ran out");
        inner.on = false;
        inner.until = None;
        inner.minutes = None;
        self.reconcile(&mut inner).await;
        self.publish(&inner);
    }

    /// Holds the inhibitor exactly while it is on and unlocked.
    async fn reconcile(&self, inner: &mut Inner) {
        let want = inner.on && !inner.locked;
        if !want {
            inner.held = None;
            inner.error = None;
            return;
        }
        if inner.held.is_some() {
            return;
        }
        match self.inhibitor.take().await {
            Ok(held) => {
                inner.held = Some(held);
                inner.error = None;
            }
            Err(err) => {
                tracing::warn!("keep awake: cannot take the idle inhibitor: {err}");
                inner.error = Some(err);
            }
        }
    }

    fn publish(&self, inner: &Inner) {
        self.hub.set(PART, inner.to_json());
    }
}

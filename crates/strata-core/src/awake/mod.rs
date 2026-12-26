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
//! It survives a restart of strata-core (an update, a crash): the inhibitor
//! is also handed to systemd's fd store as `awake` (`fdstore`), and the
//! switch (`on`, `until`, `minutes`) is kept in `$XDG_RUNTIME_DIR/strata/
//! awake.json`. A restarted daemon picks both up ([`Awake::recover`]):
//! logind never sees the inhibitor go, a timer goes on with the time left,
//! and one that ran out meanwhile comes back off. Logging out or stopping
//! the unit still ends it. The timer lives here too, so it runs out even
//! with the shell down. It goes by the wall clock, checked at least once a
//! minute, because tokio's clock stops while the machine is suspended (a
//! lid close).
//!
//! The part also lists what else holds the machine up (`holders`), so the
//! tile can name it: apps' inhibitors through the portal (`portal::inhibit`)
//! and windows holding idle off through Wayland's idle-inhibit, or a window
//! rule, which Hyprland reports as `inhibitingIdle` (#433). A window's is
//! one holder per app (its class), left out when the same app already holds
//! through the portal, so it shows once and with its reason.
//!
//! `awake.get` (and so `strata awake check`, which hypridle runs before
//! suspending) reads a copy of the state that never waits on logind. If
//! logind refuses the inhibitor on an unlock, keep awake stays on and the
//! daemon tries again, backing off from 5 s to a minute.
//!
//! Publishes the `awake` part; `awake.set` turns it on or off
//! (docs/protocol.md).

pub mod rpc;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{mpsc, Mutex};

use crate::fdstore::FdStore;
#[cfg(test)]
use crate::fdstore::NoStore;
use crate::logind::{Held, LockSink};
use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "awake";

/// The longest a timed keep awake may run: a week.
pub const MAX_MINUTES: u32 = 7 * 24 * 60;

/// How often a running timer looks at the wall clock, at most.
const TICK_MS: i64 = 60_000;

/// The inhibitor's name in systemd's fd store.
const FD_NAME: &str = "awake";

/// The first and the longest wait before taking a refused inhibitor again.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// Takes the idle inhibitor (logind's in the daemon, a fake in tests).
pub trait Inhibitor: Send + Sync {
    fn take(&self) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>>;
}

/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Awake {
    hub: Arc<StateHub>,
    inhibitor: Box<dyn Inhibitor>,
    clock: Clock,
    inner: Mutex<Inner>,
    /// The part as last published, for readers that must not wait behind a
    /// logind call holding `inner`.
    shown: std::sync::Mutex<Value>,
    /// Bumped on every switch, so a timer from an earlier one stops.
    generation: AtomicU64,
    /// The apps holding the machine up (`portal::inhibit`), as JSON, and
    /// the windows holding idle off.
    holders: std::sync::Mutex<Holders>,
    /// The name shown for a window's class (its desktop entry's).
    names: Names,
    store: Box<dyn FdStore>,
    /// Where the switch is kept across a restart; none in tests.
    keep: Option<PathBuf>,
}

/// The name shown for an app id.
pub type Names = Arc<dyn Fn(&str) -> String + Send + Sync>;

#[derive(Default)]
struct Holders {
    portal: Value,
    /// One per class, oldest first.
    windows: Vec<WindowHolder>,
}

struct WindowHolder {
    class: String,
    app: String,
    /// When it was first seen holding idle off (unix ms).
    since: i64,
}

impl Holders {
    /// The portal's holders, then each window's app that none of them
    /// already names while it holds the lock or suspend off: by app id (a
    /// Flatpak's is its class too) or by name, since a host app's id can be
    /// its desktop entry's (`org.mozilla.firefox`) and its class a short one
    /// (`firefox`).
    fn to_json(&self) -> Value {
        let portal = self.portal.as_array().cloned().unwrap_or_default();
        let same = |v: &Value, s: &str| v.as_str().is_some_and(|x| x.eq_ignore_ascii_case(s));
        let named = |w: &WindowHolder| {
            portal.iter().any(|h| {
                h["held"] == true
                    && h["what"]
                        .as_array()
                        .is_some_and(|k| k.iter().any(|k| k == "idle" || k == "sleep"))
                    && (same(&h["appId"], &w.class)
                        || (w.app != crate::portal::inhibit::names::UNKNOWN
                            && same(&h["app"], &w.app)))
            })
        };
        let windows = self.windows.iter().filter(|w| !named(w)).map(|w| {
            json!({
                "id": format!("w:{}", w.class),
                "source": "window",
                "app": w.app,
                "appId": w.class,
                "reason": null,
                "what": ["idle"],
                "since": w.since,
                "held": true,
            })
        });
        Value::Array(portal.iter().cloned().chain(windows).collect())
    }
}

/// The switch as kept across a restart.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Saved {
    on: bool,
    until: Option<i64>,
    minutes: Option<u32>,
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
    /// A task is trying to take a refused inhibitor again.
    retrying: bool,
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

    /// The inhibitor should be held, and is not.
    fn missing(&self) -> bool {
        self.on && !self.locked && self.held.is_none()
    }
}

fn wall_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Awake {
    /// Keep awake that survives a restart: its inhibitor in `store`, its
    /// switch in `keep`.
    pub fn new(
        hub: Arc<StateHub>,
        inhibitor: Box<dyn Inhibitor>,
        store: Box<dyn FdStore>,
        keep: Option<PathBuf>,
    ) -> Arc<Self> {
        Self::build(hub, inhibitor, Arc::new(wall_clock), store, keep)
    }

    #[cfg(test)]
    pub fn with_clock(
        hub: Arc<StateHub>,
        inhibitor: Box<dyn Inhibitor>,
        clock: Clock,
    ) -> Arc<Self> {
        Self::build(hub, inhibitor, clock, Box::new(NoStore), None)
    }

    fn build(
        hub: Arc<StateHub>,
        inhibitor: Box<dyn Inhibitor>,
        clock: Clock,
        store: Box<dyn FdStore>,
        keep: Option<PathBuf>,
    ) -> Arc<Self> {
        let mut initial = Inner::default().to_json();
        initial["holders"] = json!([]);
        let names: Names = Arc::new(crate::portal::inhibit::names::from_desktop_entries);
        hub.set(PART, initial.clone());
        Arc::new(Self {
            hub,
            inhibitor,
            clock,
            inner: Mutex::new(Inner::default()),
            shown: std::sync::Mutex::new(initial),
            generation: AtomicU64::new(0),
            holders: std::sync::Mutex::new(Holders {
                portal: json!([]),
                windows: Vec::new(),
            }),
            names,
            store,
            keep,
        })
    }

    /// The apps holding the machine up changed (`portal::inhibit`).
    pub fn set_holders(&self, holders: Value) {
        let mut all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        all.portal = holders;
        self.show_holders(&all);
    }

    /// The classes of the windows holding idle off now, one per window
    /// (`project`, after each read of Hyprland's windows). Publishes only
    /// when the apps among them change.
    pub fn set_windows(&self, classes: Vec<String>) {
        let mut classes = classes;
        classes.sort();
        classes.dedup();
        let known = |all: &Holders, class: &str| all.windows.iter().any(|w| w.class == class);
        let new: Vec<String> = {
            let all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
            let same = classes.len() == all.windows.len() && classes.iter().all(|c| known(&all, c));
            if same {
                return;
            }
            classes
                .iter()
                .filter(|c| !known(&all, c))
                .cloned()
                .collect()
        };
        // Named off the lock: it reads desktop entries from disk.
        let named: Vec<(String, String)> = new
            .into_iter()
            .map(|class| {
                let app = (self.names)(&class);
                (class, app)
            })
            .collect();
        let now = (self.clock)();
        let mut all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        all.windows.retain(|w| classes.contains(&w.class));
        for (class, app) in named {
            if !known(&all, &class) {
                all.windows.push(WindowHolder {
                    class,
                    app,
                    since: now,
                });
            }
        }
        self.show_holders(&all);
    }

    fn show_holders(&self, holders: &Holders) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        shown["holders"] = holders.to_json();
        self.hub.set(PART, shown.clone());
    }

    /// Picks keep awake up after a restart: the switch from `keep`, the
    /// inhibitor systemd kept (`held`, if any). On until turned off or with
    /// time left, it is on again (taking the inhibitor if none was kept);
    /// timed out meanwhile, or off, the kept inhibitor goes.
    pub async fn recover(self: &Arc<Self>, held: Option<Held>) {
        let saved: Option<Saved> = self
            .keep
            .as_deref()
            .and_then(crate::portal::inhibit::recover::load);
        let now = (self.clock)();
        let mut inner = self.inner.lock().await;
        match saved {
            Some(saved) if saved.on && saved.until.is_none_or(|u| u > now) => {
                inner.on = true;
                inner.until = saved.until;
                inner.minutes = saved.minutes;
                let kept = held.is_some();
                if !inner.locked {
                    inner.held = held;
                }
                if inner.held.is_none() && kept {
                    self.store.remove(FD_NAME);
                }
                self.reconcile(&mut inner).await;
                let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
                if let Some(until) = inner.until {
                    tokio::spawn(self.clone().run_timer(generation, until));
                }
                tracing::info!(
                    "keep awake: recovered after a restart (on, {}{})",
                    match inner.until {
                        None => "until turned off".to_owned(),
                        Some(u) => format!("{} min left", (u - now).div_euclid(60_000).max(0) + 1),
                    },
                    if kept {
                        ""
                    } else {
                        "; the inhibitor was taken again"
                    }
                );
                self.retry_if_refused(&mut inner);
            }
            Some(saved) if saved.on => {
                tracing::info!("keep awake: ran out while strata-core was down; off");
                if held.is_some() {
                    self.store.remove(FD_NAME);
                }
            }
            _ => {
                if held.is_some() {
                    self.store.remove(FD_NAME);
                }
            }
        }
        self.publish(&inner);
    }

    /// The part's current value. Never waits, even while a logind call is
    /// in flight.
    pub fn get(&self) -> Value {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// A sink for the session's lock state (`logind::watch`) that applies
    /// the changes one at a time, in the order they came.
    pub fn lock_sink(self: &Arc<Self>) -> LockSink {
        let (tx, mut rx) = mpsc::unbounded_channel::<bool>();
        let this = self.clone();
        tokio::spawn(async move {
            while let Some(locked) = rx.recv().await {
                this.set_locked(locked).await;
            }
        });
        Box::new(move |locked| {
            let _ = tx.send(locked);
        })
    }

    /// Turns keep awake on, for `minutes` or until turned off, or off.
    /// Turning it on again restarts the clock from now. Turning it on from
    /// off fails, leaving it off, if the inhibitor cannot be taken; while it
    /// is already on (an earlier refusal being retried), a new duration
    /// applies and the retry goes on.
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
        let was_on = inner.on;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        inner.on = on;
        inner.until = minutes.map(|m| (self.clock)() + i64::from(m) * 60_000);
        inner.minutes = minutes;
        self.reconcile(&mut inner).await;
        if let Some(err) = inner.error.clone().filter(|_| !was_on) {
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
        if let Some(until) = inner.until {
            tokio::spawn(self.clone().run_timer(generation, until));
        }
        self.retry_if_refused(&mut inner);
        self.publish(&inner);
        Ok(self.value(&inner))
    }

    /// The session's lock state: while locked, the inhibitor is let go.
    pub async fn set_locked(self: &Arc<Self>, locked: bool) {
        let mut inner = self.inner.lock().await;
        if inner.locked == locked {
            return;
        }
        inner.locked = locked;
        self.reconcile(&mut inner).await;
        self.retry_if_refused(&mut inner);
        self.publish(&inner);
    }

    /// Ends a timed keep awake once the wall clock reaches `until`. tokio's
    /// clock stops during a suspend, so it sleeps a minute at most at a
    /// time and asks the wall clock again.
    async fn run_timer(self: Arc<Self>, generation: u64, until: i64) {
        loop {
            if self.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let left = until - (self.clock)();
            if left <= 0 {
                break;
            }
            let step = left.min(TICK_MS) as u64;
            tokio::time::sleep(Duration::from_millis(step)).await;
        }
        let mut inner = self.inner.lock().await;
        if self.generation.load(Ordering::SeqCst) != generation || !inner.on {
            return;
        }
        tracing::info!("keep awake ran out");
        inner.on = false;
        inner.until = None;
        inner.minutes = None;
        self.reconcile(&mut inner).await;
        self.publish(&inner);
    }

    /// After a refusal while it is on and unlocked, tries again in the
    /// background (5 s, then doubling to a minute) until it holds the
    /// inhibitor or no longer wants it.
    fn retry_if_refused(self: &Arc<Self>, inner: &mut Inner) {
        if !inner.missing() || inner.retrying {
            return;
        }
        inner.retrying = true;
        let this = self.clone();
        tokio::spawn(async move {
            let mut wait = RETRY_FIRST;
            loop {
                tokio::time::sleep(wait).await;
                let mut inner = this.inner.lock().await;
                if !inner.missing() {
                    inner.retrying = false;
                    return;
                }
                this.reconcile(&mut inner).await;
                this.publish(&inner);
                if inner.held.is_some() {
                    tracing::info!("keep awake: took the idle inhibitor after a refusal");
                    inner.retrying = false;
                    return;
                }
                wait = (wait * 2).min(RETRY_MAX);
            }
        });
    }

    /// Holds the inhibitor exactly while it is on and unlocked, with a copy
    /// in systemd's store.
    async fn reconcile(&self, inner: &mut Inner) {
        let want = inner.on && !inner.locked;
        if !want {
            if inner.held.take().is_some() {
                self.store.remove(FD_NAME);
            }
            inner.error = None;
            return;
        }
        if inner.held.is_some() {
            return;
        }
        match self.inhibitor.take().await {
            Ok(held) => {
                self.store.store(FD_NAME, &held);
                inner.held = Some(held);
                inner.error = None;
            }
            Err(err) => {
                tracing::warn!("keep awake: cannot take the idle inhibitor: {err}");
                inner.error = Some(err);
            }
        }
    }

    /// The part: the switch and the holders.
    fn value(&self, inner: &Inner) -> Value {
        let mut value = inner.to_json();
        value["holders"] = self
            .holders
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .to_json();
        value
    }

    fn publish(&self, inner: &Inner) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        let value = self.value(inner);
        *shown = value.clone();
        self.hub.set(PART, value);
        drop(shown);
        self.save(inner);
    }

    /// Keeps the switch for a restart.
    fn save(&self, inner: &Inner) {
        let Some(path) = &self.keep else { return };
        let saved = Saved {
            on: inner.on,
            until: inner.until,
            minutes: inner.minutes,
        };
        if let Err(err) = crate::portal::inhibit::recover::save(path, &saved) {
            tracing::warn!(
                "keep awake: cannot write {}: {err}; a restart will turn it off",
                path.display()
            );
        }
    }
}

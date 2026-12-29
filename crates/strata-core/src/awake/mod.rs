//! Keep awake: a manual switch that holds off the idle chain (lock, screens
//! off, suspend) until it is turned off or its time runs out.
//!
//! While it is on and the session is unlocked, the daemon holds a logind
//! `idle` block inhibitor, which strata-idled honours for every step of the
//! idle chain. While the session is locked it holds a `sleep` block instead,
//! so the screens go off behind the lock as usual but the machine stays up;
//! strata-idled suspends as soon as that goes (a keep awake that runs out
//! behind the lock). The swap takes the new inhibitor before letting the old
//! one go, so nothing is held off for a moment. Locking never turns keep
//! awake off.
//!
//! It survives a restart of strata-core (an update, a crash): the inhibitor
//! is also handed to systemd's fd store as `awake` (or `awake-sleep`, the
//! locked one; `fdstore`), and the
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
//! tile can name it: apps' inhibitors through the portal (`portal::inhibit`),
//! the rest of logind's block inhibitors (`ListInhibitors`, [`logind`]):
//! `org.freedesktop.ScreenSaver` callers, which strata-idled holds for them,
//! and anything under `systemd-inhibit`; and windows holding idle off
//! through Wayland's idle-inhibit, or a window rule, which Hyprland reports
//! as `inhibitingIdle` (#433). A window's is one holder per app (its class).
//! A logind or window holder is left out when an app holding before it in
//! that order is the same app, so each shows once, with its reason.
//!
//! The part also carries strata-idled's state (`idle`, [`bus`]): each
//! step's timeout as it is counting, and whether suspend is waiting.
//!
//! `awake.get` reads a copy of the state that never waits on logind. If
//! logind refuses the inhibitor (on an unlock or a lock), keep awake stays
//! on, keeps the one it has, and the daemon tries again, backing off from
//! 5 s to a minute.
//!
//! Agent sessions hold the machine up too ([`agents`]): while one is
//! working, and keep awake is off, the daemon holds a `sleep` block of its
//! own (`Kind::Agents`, "Agent sessions working"), through the same
//! machinery: one inhibitor at a time, swapped without a gap, kept in the
//! fd store (`awake-agents`) and taken again after a refusal. Keep awake on
//! holds more (`idle`, or `sleep` while locked), so it stands for both. The
//! sessions are holders (`"source": "agent"`). The hold is never saved: a
//! restarted daemon keeps the one systemd kept for [`AGENTS_GRACE_MS`], or
//! until the agent host has attached, and the sessions decide from then on.
//!
//! Publishes the `awake` part; `awake.set` turns it on or off
//! (docs/protocol.md).

pub mod bus;
pub mod logind;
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
use strata_agents::keep_awake as agents;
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

/// After a restart, how long a kept agents' hold stays without a working
/// session, unless the agent host attaches first.
pub const AGENTS_GRACE_MS: i64 = 60_000;

/// How long the agents' hold is let go for a suspend asked for by hand or
/// by a critical battery ([`Awake::let_go_for_suspend`]): logind refuses a
/// suspend while it is held.
pub const SUSPEND_GRACE: Duration = Duration::from_secs(60);

/// Which inhibitor the part holds: keep awake's `idle` while unlocked and
/// `sleep` while locked, or, with keep awake off, the working sessions'
/// `sleep` (`Agents`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Idle,
    Sleep,
    Agents,
}

impl Kind {
    /// Every kind, as main.rs looks for them in the fd store.
    pub const ALL: [Kind; 3] = [Kind::Idle, Kind::Sleep, Kind::Agents];

    /// logind's name for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Sleep | Self::Agents => "sleep",
        }
    }

    /// Its name in systemd's fd store.
    pub fn fd_name(self) -> &'static str {
        match self {
            Self::Idle => "awake",
            Self::Sleep => "awake-sleep",
            Self::Agents => "awake-agents",
        }
    }

    /// Why, as logind lists it (`systemd-inhibit --list`).
    pub fn why(self) -> &'static str {
        match self {
            Self::Idle | Self::Sleep => "Keep awake",
            Self::Agents => "Agent sessions working",
        }
    }
}

/// The first and the longest wait before taking a refused inhibitor again.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// Takes keep awake's inhibitor of a kind (logind's in the daemon, a fake
/// in tests).
pub trait Inhibitor: Send + Sync {
    fn take(&self, kind: Kind) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>>;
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
    /// The apps holding the machine up (`portal::inhibit`), as JSON,
    /// logind's other holders, the windows holding idle off, and
    /// strata-idled's state.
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
    /// logind's block inhibitors held by others, oldest first.
    logind: Vec<logind::Holder>,
    /// One per class, oldest first.
    windows: Vec<WindowHolder>,
    /// strata-idled's state (`bus::idle_json`), null while it is not on the
    /// bus.
    idle: Value,
    /// The agent sessions working now, oldest first ([`agents`]).
    agents: Vec<agents::Holder>,
    /// An inhibitor that holds suspend off is held now (the agents', or
    /// keep awake's, which stands for it): the sessions' `held`.
    agents_held: bool,
}

struct WindowHolder {
    class: String,
    app: String,
    /// When it was first seen holding idle off (unix ms).
    since: i64,
}

impl Holders {
    /// The portal's holders, then logind's, then each window's app, each
    /// left out when one before it already names the same app while it
    /// holds the lock or suspend off: by app id (a Flatpak's is its class
    /// too) or by name, since a host app's id can be its desktop entry's
    /// (`org.mozilla.firefox`) and its class a short one (`firefox`).
    fn to_json(&self) -> Value {
        let mut shown: Vec<Value> = self.portal.as_array().cloned().unwrap_or_default();
        for holder in &self.logind {
            let value = holder.to_json();
            if !names_same_app(&shown, &value) {
                shown.push(value);
            }
        }
        for w in &self.windows {
            let value = json!({
                "id": format!("w:{}", w.class),
                "source": "window",
                "app": w.app,
                "appId": w.class,
                "reason": null,
                "what": ["idle"],
                "since": w.since,
                "held": true,
            });
            if !names_same_app(&shown, &value) {
                shown.push(value);
            }
        }
        // A session's title is no app's name: never left out.
        shown.extend(self.agents.iter().map(|h| h.to_json(self.agents_held)));
        Value::Array(shown)
    }
}

/// Whether one of `shown`, holding the lock or suspend off now, is the same
/// app as `holder`: the same app id, or the same name (unless that is
/// "An app", which says nothing).
fn names_same_app(shown: &[Value], holder: &Value) -> bool {
    let same = |a: &Value, b: &Value| match (a.as_str(), b.as_str()) {
        (Some(a), Some(b)) => !a.is_empty() && a.eq_ignore_ascii_case(b),
        _ => false,
    };
    let known_name = holder["app"]
        .as_str()
        .is_some_and(|a| a != crate::portal::inhibit::names::UNKNOWN);
    shown.iter().any(|h| {
        h["held"] == true
            && h["what"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "idle" || k == "sleep"))
            && (same(&h["appId"], &holder["appId"])
                || (known_name && same(&h["app"], &holder["app"])))
    })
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
    /// The inhibitor held now, and its kind.
    held: Option<(Kind, Held)>,
    /// Why logind last refused the inhibitor; cleared once it is taken or
    /// no longer wanted.
    error: Option<String>,
    /// A task is trying to take a refused inhibitor again.
    retrying: bool,
    /// An agent session is working ([`agents`]).
    agents: bool,
    /// After a restart that kept the agents' hold: it stays until then
    /// (unix ms) even with no session working, unless the host attaches.
    agents_kept_until: Option<i64>,
    /// The agents' hold is let go for a suspend ([`SUSPEND_GRACE`]); the
    /// number of the latest, so an earlier one's end does not end it.
    agents_paused: Option<u64>,
    /// Suspends let go for so far.
    pauses: u64,
    /// The agent host was attached when the sessions last said.
    host_attached: bool,
}

impl Inner {
    fn to_json(&self) -> Value {
        json!({
            "on": self.on,
            "until": self.until,
            "minutes": self.minutes,
            "locked": self.locked,
            "inhibiting": self.held.is_some(),
            "inhibitor": self.held.as_ref().map(|(kind, _)| kind.as_str()),
            "agents": self.agents,
            "error": self.error,
        })
    }

    /// The kind that should be held now, if any.
    fn wanted(&self) -> Option<Kind> {
        match (self.on, self.locked, self.agents) {
            (true, false, _) => Some(Kind::Idle),
            (true, true, _) => Some(Kind::Sleep),
            (false, _, true) if self.agents_paused.is_none() => Some(Kind::Agents),
            (false, _, _) => None,
        }
    }

    /// An inhibitor should be held, and the one held (if any) is not it.
    fn missing(&self) -> bool {
        self.wanted()
            .is_some_and(|want| self.held.as_ref().map(|(k, _)| *k) != Some(want))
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
        initial["idle"] = Value::Null;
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
                idle: Value::Null,
                ..Holders::default()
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

    /// logind's block inhibitors held by others now (`logind::group`),
    /// named off the lock: a ScreenSaver caller's app id by its desktop
    /// entry. Each keeps when it was first seen while it stays.
    pub fn set_logind(&self, groups: Vec<logind::Group>) {
        let known: Vec<logind::Holder> = self
            .holders
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logind
            .clone();
        let now = (self.clock)();
        let holders = logind::holders(groups, &known, now, &*self.names);
        let mut all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        if all.logind == holders {
            return;
        }
        all.logind = holders;
        self.show_holders(&all);
    }

    /// strata-idled's state as the part shows it (`bus::idle_json`), or
    /// null while it is not on the bus.
    pub fn set_idle(&self, idle: Value) {
        let mut all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        if all.idle == idle {
            return;
        }
        all.idle = idle;
        self.show_holders(&all);
    }

    fn show_holders(&self, holders: &Holders) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        shown["holders"] = holders.to_json();
        shown["idle"] = holders.idle.clone();
        self.hub.set(PART, shown.clone());
    }

    /// Picks keep awake up after a restart: the switch from `keep`, the
    /// inhibitors systemd kept (`kept`: `awake`'s, `awake-sleep`'s and
    /// `awake-agents`', if any). On until turned off or with time left, it
    /// is on again, keeping a kept inhibitor (the kind it wants now, else
    /// another until the swap) and taking one if none was kept; timed out
    /// meanwhile, or off, the kept ones go, but for the agents' one: it
    /// stays for [`AGENTS_GRACE_MS`], or until the sessions say
    /// ([`Self::set_agents`]).
    pub async fn recover(self: &Arc<Self>, kept: Vec<(Kind, Held)>) {
        let saved: Option<Saved> = self
            .keep
            .as_deref()
            .and_then(crate::portal::inhibit::recover::load);
        let now = (self.clock)();
        let mut inner = self.inner.lock().await;
        let any_kept = !kept.is_empty();
        if kept.iter().any(|(kind, _)| *kind == Kind::Agents) {
            inner.agents = true;
            tracing::info!("keep awake: kept the agents' hold across a restart");
            self.start_agents_grace(&mut inner, now);
        }
        match saved {
            Some(saved) if saved.on && saved.until.is_none_or(|u| u > now) => {
                inner.on = true;
                inner.until = saved.until;
                inner.minutes = saved.minutes;
                let want = inner.wanted();
                let mut kept = kept;
                // The kind wanted now first, then the other.
                kept.sort_by_key(|(kind, _)| Some(*kind) != want);
                let mut kept = kept.into_iter();
                inner.held = kept.next();
                for (kind, _) in kept {
                    self.store.remove(kind.fd_name());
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
                    if any_kept {
                        ""
                    } else {
                        "; the inhibitor was taken again"
                    }
                );
                self.retry_if_refused(&mut inner);
            }
            saved => {
                if saved.is_some_and(|s| s.on) {
                    tracing::info!("keep awake: ran out while strata-core was down; off");
                }
                for (kind, held) in kept {
                    if kind == Kind::Agents {
                        inner.held = Some((kind, held));
                    } else {
                        self.store.remove(kind.fd_name());
                    }
                }
            }
        }
        self.publish(&inner);
    }

    /// The agent sessions working now ([`agents`]), and whether the agent
    /// host is attached. While one works and keep awake is off, the
    /// agents' `sleep` block is held. With none, a hold kept across a
    /// restart stays until [`AGENTS_GRACE_MS`] has passed or the host has
    /// attached (and listed its background tasks).
    pub async fn set_agents(self: &Arc<Self>, holders: Vec<agents::Holder>, host_attached: bool) {
        let want = !holders.is_empty();
        {
            let mut all = self.holders.lock().unwrap_or_else(|e| e.into_inner());
            if all.agents != holders {
                all.agents = holders;
                self.show_holders(&all);
            }
        }
        let now = (self.clock)();
        let mut inner = self.inner.lock().await;
        // The host went away (a dropped connection, a restart of the
        // sidecar): its sessions' background tasks may run on, unknown
        // until it is back. Held on as after a restart of strata-core.
        let detached = inner.host_attached && !host_attached;
        inner.host_attached = host_attached;
        if detached && inner.agents && !want && inner.agents_kept_until.is_none() {
            tracing::info!("keep awake: the agent host left; the agents' hold waits for it");
            self.start_agents_grace(&mut inner, now);
        }
        let grace =
            !want && !host_attached && inner.agents_kept_until.is_some_and(|until| now < until);
        if !grace {
            inner.agents_kept_until = None;
        }
        let agents = want || grace;
        if inner.agents == agents {
            return;
        }
        inner.agents = agents;
        tracing::info!(
            "keep awake: {}",
            if agents {
                "an agent session is working; suspend waits"
            } else {
                "no agent session is working"
            }
        );
        self.reconcile(&mut inner).await;
        self.retry_if_refused(&mut inner);
        self.publish(&inner);
    }

    /// A suspend asked for by hand (the palette's, `session.end`) or by a
    /// critical battery: the agents' hold goes for [`SUSPEND_GRACE`], since
    /// logind would refuse the suspend while it holds. Keep awake's own is
    /// left alone (its `idle` does not stop a suspend, and its locked
    /// `sleep` is the user's to turn off).
    pub async fn let_go_for_suspend(self: &Arc<Self>, why: &str) {
        let mut inner = self.inner.lock().await;
        // Not `generation`, which would stop keep awake's timer.
        inner.pauses += 1;
        let pause = inner.pauses;
        inner.agents_paused = Some(pause);
        if inner
            .held
            .as_ref()
            .is_some_and(|(kind, _)| *kind == Kind::Agents)
        {
            tracing::info!("keep awake: {why}: the agents' hold is let go for a minute");
        }
        self.reconcile(&mut inner).await;
        self.publish(&inner);
        drop(inner);
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SUSPEND_GRACE).await;
            let mut inner = this.inner.lock().await;
            if inner.agents_paused != Some(pause) {
                return;
            }
            inner.agents_paused = None;
            this.reconcile(&mut inner).await;
            this.retry_if_refused(&mut inner);
            this.publish(&inner);
        });
    }

    /// The agents' hold stays for [`AGENTS_GRACE_MS`] with no session
    /// working, unless the host attaches first: after a restart, or while
    /// the host is away.
    fn start_agents_grace(self: &Arc<Self>, inner: &mut Inner, now: i64) {
        inner.agents_kept_until = Some(now + AGENTS_GRACE_MS);
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(AGENTS_GRACE_MS as u64)).await;
            this.end_agents_grace().await;
        });
    }

    /// A hold kept for the host, once its grace is over, goes unless a
    /// session is working by then.
    async fn end_agents_grace(self: &Arc<Self>) {
        let working = !self
            .holders
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .agents
            .is_empty();
        let now = (self.clock)();
        let mut inner = self.inner.lock().await;
        // A later grace has its own timer.
        if inner.agents_kept_until.is_none_or(|until| now < until) {
            return;
        }
        inner.agents_kept_until = None;
        if working || !inner.agents {
            return;
        }
        tracing::info!("keep awake: no agent session is working, and the host is not back");
        inner.agents = false;
        self.reconcile(&mut inner).await;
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
        // Only keep awake's own refusal: one of the agents' hold (being
        // retried) is not this call's.
        if let Some(err) = inner.error.clone().filter(|_| on && !was_on) {
            let refused = inner.wanted().unwrap_or(Kind::Idle);
            inner.on = false;
            inner.until = None;
            inner.minutes = None;
            // The agents' hold, if any, is what is wanted again: it still
            // holds it, so the refusal is no longer the part's.
            if inner.agents {
                self.reconcile(&mut inner).await;
            }
            self.publish(&inner);
            return Err(RpcError::internal(format!(
                "logind refused the {} inhibitor: {err}",
                refused.as_str()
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

    /// The session's lock state: while locked, the `idle` inhibitor gives
    /// way to a `sleep` one, and back on unlock.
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

    /// After a refusal while it is on, tries again in the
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
                if !inner.missing() {
                    tracing::info!("keep awake: took its inhibitor after a refusal");
                    inner.retrying = false;
                    return;
                }
                wait = (wait * 2).min(RETRY_MAX);
            }
        });
    }

    /// Holds the wanted inhibitor exactly while it is on (`idle` unlocked,
    /// `sleep` locked), with a copy in systemd's store. A swap takes the
    /// new one before letting the old one go; if logind refuses the new
    /// one, the old one stays.
    async fn reconcile(&self, inner: &mut Inner) {
        let Some(want) = inner.wanted() else {
            if let Some((kind, _)) = inner.held.take() {
                self.store.remove(kind.fd_name());
            }
            inner.error = None;
            return;
        };
        if inner.held.as_ref().is_some_and(|(kind, _)| *kind == want) {
            inner.error = None;
            return;
        }
        match self.inhibitor.take(want).await {
            Ok(held) => {
                self.store.store(want.fd_name(), &held);
                if let Some((old, _)) = inner.held.replace((want, held)) {
                    self.store.remove(old.fd_name());
                }
                inner.error = None;
            }
            Err(err) => {
                tracing::warn!(
                    "keep awake: cannot take the {} inhibitor: {err}",
                    want.as_str()
                );
                inner.error = Some(err);
            }
        }
    }

    /// The part: the switch and the holders.
    fn value(&self, inner: &Inner) -> Value {
        let mut value = inner.to_json();
        let mut holders = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        holders.agents_held = inner.held.is_some();
        value["holders"] = holders.to_json();
        value["idle"] = holders.idle.clone();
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

//! `org.freedesktop.impl.portal.Inhibit` (#290): apps' inhibit requests as
//! logind inhibitors strata-core holds for them, and the session-state
//! monitor behind the palette's Log out, Reboot and Power off.
//!
//! **Holders.** Each `Inhibit` call becomes a holder: one logind block
//! inhibitor per thing it stops, named for the app (`who`) and its reason
//! (`why`), so `systemd-inhibit --list` shows the app too. The portal's
//! flags map as idle (8) → `idle`, suspend (4) → `sleep`, logout (1) and
//! user switch (2) → `shutdown`. A request answers once logind has granted
//! all of them; if logind refuses one, none is kept and the call fails (the
//! frontend answers the app 2). It is not retried: the app can ask again.
//!
//! **Locked**, a holder's `idle` inhibitor is let go and taken again on
//! unlock, as keep awake's is, so the screens may go off behind the lock;
//! `sleep` and `shutdown` hold throughout. hypridle tries to suspend once per
//! idle stretch, so a refused suspend would not come back: `strata awake
//! check` (the suspend step's `condition_cmd`) also says "stay up" while an
//! app holds `sleep`, and hypridle retries it every minute.
//!
//! **Released** on the request's `Close` (the frontend sends it when the app
//! closes it or leaves the bus), when the frontend itself leaves the bus,
//! and by "anyway" in the palette ([`Inhibits::end`]) or a critical battery
//! ([`Inhibits::release_for_battery`]), which logind would refuse otherwise.
//!
//! **Kept across a restart** of strata-core through systemd's fd store
//! (`fdstore`), with what each fd stands for in
//! `$XDG_RUNTIME_DIR/strata/inhibit.json` ([`recover`]). On start a holder
//! is kept only if its frontend and its app are both still on the bus.
//!
//! **Monitors.** `CreateMonitor` sessions are told `screensaver-active` (the
//! lock state) and `session-state`: running (1), query-end (2) when the
//! palette asks before ending the session ([`Inhibits::query_end`]), ending
//! (3) once it goes ahead. Apps answer query-end with `QueryEndResponse`,
//! GTK's after adding a logout inhibit in their handler, so the apps that
//! asked to finish first are the `shutdown` holders after the answers.
//!
//! The holders are shown in the `awake` part (`holders`), through
//! [`Publish`]. The D-Bus side is [`dbus`]; this module never touches a bus.

pub mod dbus;
pub mod names;
pub mod recover;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex, Notify};

use crate::fdstore::FdStore;
#[cfg(test)]
use crate::fdstore::NoStore;
use crate::logind::{Held, LockSink};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The portal's flags.
pub const FLAG_LOGOUT: u32 = 1;
pub const FLAG_USER_SWITCH: u32 = 2;
pub const FLAG_SUSPEND: u32 = 4;
pub const FLAG_IDLE: u32 = 8;

/// How long the palette waits for apps to answer query-end.
pub const QUERY_END_WAIT: Duration = Duration::from_secs(1);

/// After "anyway", the session counts as ending this long; if it is still
/// there after (the command failed), it is running again.
pub const ENDING_FOR: Duration = Duration::from_secs(60);

/// After the last query-end answer, how long the apps' inhibit calls have
/// to arrive. GTK answers right after starting the logout inhibit it adds in
/// its handler, without waiting for it, and the frontend forwards that
/// inhibit only after checking the app's permissions, so the answer can
/// reach strata first.
pub const QUERY_END_GRACE: Duration = Duration::from_millis(300);

/// How long after `CreateMonitor` a new monitor is told the state.
const FIRST_STATE_AFTER: Duration = Duration::from_millis(200);

/// What a logind inhibitor stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Idle,
    Sleep,
    Shutdown,
}

impl Kind {
    /// logind's `what`, and the name in the `awake` part.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
        }
    }

    /// The kinds a portal request's flags ask for, in this order.
    pub fn from_flags(flags: u32) -> Vec<Kind> {
        let mut kinds = Vec::new();
        if flags & FLAG_IDLE != 0 {
            kinds.push(Self::Idle);
        }
        if flags & FLAG_SUSPEND != 0 {
            kinds.push(Self::Sleep);
        }
        if flags & (FLAG_LOGOUT | FLAG_USER_SWITCH) != 0 {
            kinds.push(Self::Shutdown);
        }
        kinds
    }
}

/// Takes logind block inhibitors (logind's in the daemon, a fake in tests).
pub trait Logind: Send + Sync {
    fn take<'a>(
        &'a self,
        what: Kind,
        who: &'a str,
        why: &'a str,
    ) -> BoxFuture<'a, Result<Held, String>>;
}

/// What the core asks of the D-Bus side.
pub trait Portal: Send + Sync {
    /// Emits `StateChanged` for a monitor.
    fn state_changed(
        &self,
        session: String,
        screensaver_active: bool,
        state: u32,
    ) -> BoxFuture<'static, ()>;
    /// Takes down the Request a holder was exported at, once strata let the
    /// holder go itself.
    fn forget_request(&self, handle: String) -> BoxFuture<'static, ()>;
}

/// Whether a bus name has an owner (recovery's checks).
pub trait Bus: Send + Sync {
    fn has_owner<'a>(&'a self, name: &'a str) -> BoxFuture<'a, bool>;
}

/// Told the holders, as the `awake` part's `holders`.
pub type Publish = Box<dyn Fn(Value) + Send + Sync>;
/// An app id to the name shown for it.
pub type Names = Arc<dyn Fn(&str) -> String + Send + Sync>;
/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The session's state, as monitors are told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Running = 1,
    QueryEnd = 2,
    Ending = 3,
}

/// What the palette is about to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndAction {
    Logout,
    Reboot,
    Poweroff,
    Suspend,
}

impl EndAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Logout => "log out",
            Self::Reboot => "reboot",
            Self::Poweroff => "power off",
            Self::Suspend => "suspend",
        }
    }

    /// The inhibitors logind would refuse it for, which "anyway" lets go.
    /// Logging out is not one logind blocks.
    fn blocked_by(self) -> &'static [Kind] {
        match self {
            Self::Logout => &[],
            Self::Reboot | Self::Poweroff => &[Kind::Shutdown],
            Self::Suspend => &[Kind::Sleep],
        }
    }
}

/// A new request, as the D-Bus side passes it.
pub struct Request {
    pub handle: String,
    /// The frontend connection that made the call.
    pub frontend: Option<String>,
    pub app_id: String,
    pub flags: u32,
    pub reason: String,
}

struct Holder {
    id: u64,
    handle: String,
    frontend: Option<String>,
    app_id: String,
    app: String,
    reason: String,
    /// What it still stops (anyway takes kinds away).
    kinds: Vec<Kind>,
    since: i64,
    held: HashMap<Kind, Held>,
}

impl Holder {
    fn fd_name(id: u64, kind: Kind) -> String {
        format!("inhibit-{id}-{}", kind.as_str())
    }

    fn wants(&self, kind: Kind, locked: bool) -> bool {
        self.kinds.contains(&kind) && !(kind == Kind::Idle && locked)
    }

    fn fully_held(&self, locked: bool) -> bool {
        self.kinds
            .iter()
            .filter(|k| self.wants(**k, locked))
            .all(|k| self.held.contains_key(k))
    }

    /// "Files (copying 3 files)", for the log.
    fn describe(&self) -> String {
        if self.reason.is_empty() {
            self.app.clone()
        } else {
            format!("{} ({})", self.app, self.reason)
        }
    }

    fn to_json(&self, locked: bool) -> Value {
        json!({
            "id": format!("h{}", self.id),
            "source": "portal",
            "app": self.app,
            "appId": self.app_id,
            "reason": self.reason,
            "what": self.kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            "since": self.since,
            "held": self.fully_held(locked) && self.kinds.iter().any(|k| self.wants(*k, locked)),
        })
    }

    fn saved(&self) -> recover::SavedHolder {
        recover::SavedHolder {
            id: self.id,
            handle: self.handle.clone(),
            frontend: self.frontend.clone(),
            app_id: self.app_id.clone(),
            app: self.app.clone(),
            reason: self.reason.clone(),
            kinds: self.kinds.clone(),
            since: self.since,
        }
    }
}

struct Monitor {
    frontend: Option<String>,
    app_id: String,
    /// Answered the current query-end.
    answered: bool,
}

struct Inner {
    holders: BTreeMap<u64, Holder>,
    next_id: u64,
    locked: bool,
    monitors: BTreeMap<String, Monitor>,
    state: SessionState,
    /// Bumped by every query and end, so a stale timer does nothing.
    generation: u64,
}

impl Inner {
    fn all_answered(&self) -> bool {
        self.monitors.values().all(|m| m.answered)
    }
}

/// What was carried over from before a restart, until the portal is up to
/// take it.
struct Pending {
    saved: recover::Saved,
    fds: HashMap<String, Vec<OwnedFd>>,
}

/// A holder and a monitor brought back after a restart, for the D-Bus side
/// to export again.
pub struct Recovered {
    pub requests: Vec<(String, Option<String>)>,
    pub monitors: Vec<(String, Option<String>)>,
}

pub struct Inhibits {
    logind: Box<dyn Logind>,
    store: Box<dyn FdStore>,
    /// The file holders are kept in across a restart; none in tests.
    keep: Option<PathBuf>,
    names: Names,
    clock: Clock,
    publish: Publish,
    portal: OnceLock<Arc<dyn Portal>>,
    pending: std::sync::Mutex<Option<Pending>>,
    inner: Mutex<Inner>,
    /// Woken by every query-end answer.
    answers: Notify,
    query_wait: Duration,
    query_grace: Duration,
    ending_for: Duration,
}

fn wall_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// How a new [`Inhibits`] is wired.
pub struct Parts {
    pub logind: Box<dyn Logind>,
    pub store: Box<dyn FdStore>,
    pub keep: Option<PathBuf>,
    pub names: Names,
    pub publish: Publish,
}

impl Inhibits {
    pub fn new(parts: Parts) -> Arc<Self> {
        Self::with(parts, Arc::new(wall_clock), QUERY_END_WAIT, ENDING_FOR)
    }

    /// For tests: no store, no file, the names as given.
    #[cfg(test)]
    pub fn for_tests(
        logind: Box<dyn Logind>,
        publish: Publish,
        clock: Clock,
        query_wait: Duration,
    ) -> Arc<Self> {
        Self::with(
            Parts {
                logind,
                store: Box::new(NoStore),
                keep: None,
                names: Arc::new(names::fallback),
                publish,
            },
            clock,
            query_wait,
            Duration::from_secs(60),
        )
    }

    fn with(parts: Parts, clock: Clock, query_wait: Duration, ending_for: Duration) -> Arc<Self> {
        Arc::new(Self {
            logind: parts.logind,
            store: parts.store,
            keep: parts.keep,
            names: parts.names,
            clock,
            publish: parts.publish,
            portal: OnceLock::new(),
            pending: std::sync::Mutex::new(None),
            inner: Mutex::new(Inner {
                holders: BTreeMap::new(),
                next_id: 1,
                locked: false,
                monitors: BTreeMap::new(),
                state: SessionState::Running,
                generation: 0,
            }),
            answers: Notify::new(),
            query_wait,
            query_grace: QUERY_END_GRACE,
            ending_for,
        })
    }

    /// The D-Bus side, once it is up.
    pub fn set_portal(&self, portal: Arc<dyn Portal>) {
        let _ = self.portal.set(portal);
    }

    /// What was saved before a restart and the fds systemd passed back for
    /// it (`inhibit-*`), until [`Self::recover`] takes them.
    pub fn carry_over(&self, saved: recover::Saved, fds: HashMap<String, Vec<OwnedFd>>) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending { saved, fds });
    }

    // ---- requests ----

    /// Takes the inhibitors a request asks for and keeps them for the app.
    pub async fn inhibit(&self, request: Request) -> Result<(), String> {
        let kinds = Kind::from_flags(request.flags);
        if kinds.is_empty() {
            return Ok(());
        }
        let mut inner = self.inner.lock().await;
        if inner.holders.values().any(|h| h.handle == request.handle) {
            return Err(format!("request {} is already held", request.handle));
        }
        let id = inner.next_id;
        inner.next_id += 1;
        let mut holder = Holder {
            id,
            handle: request.handle,
            frontend: request.frontend,
            app: (self.names)(&request.app_id),
            app_id: request.app_id,
            reason: request.reason,
            kinds,
            since: (self.clock)(),
            held: HashMap::new(),
        };
        for kind in holder.kinds.clone() {
            if !holder.wants(kind, inner.locked) {
                continue;
            }
            match self.logind.take(kind, &holder.app, &holder.reason).await {
                Ok(held) => {
                    holder.held.insert(kind, held);
                }
                Err(err) => {
                    tracing::warn!(
                        "inhibit: logind refused {} the {} inhibitor: {err}",
                        holder.describe(),
                        kind.as_str()
                    );
                    return Err(format!(
                        "logind refused the {} inhibitor: {err}",
                        kind.as_str()
                    ));
                }
            }
        }
        tracing::info!(
            "inhibit: {} holds {}",
            holder.describe(),
            holder
                .kinds
                .iter()
                .map(|k| k.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        inner.holders.insert(id, holder);
        // The file first, then the fds: a restart in between finds an entry
        // without an fd, and takes the inhibitor again.
        self.save(&inner);
        let holder = &inner.holders[&id];
        for kind in &holder.kinds {
            if let Some(held) = holder.held.get(kind) {
                self.store.store(&Holder::fd_name(id, *kind), held);
            }
        }
        self.publish_holders(&inner);
        Ok(())
    }

    /// The frontend closed a request: its inhibitors go.
    pub async fn close(&self, handle: &str) {
        let mut inner = self.inner.lock().await;
        let Some(id) = inner
            .holders
            .values()
            .find(|h| h.handle == handle)
            .map(|h| h.id)
        else {
            return;
        };
        if let Some(holder) = self.remove_holder(&mut inner, id) {
            tracing::info!("inhibit: {} let go", holder.describe());
        }
        self.save(&inner);
        self.publish_holders(&inner);
    }

    /// The frontend left the bus: nobody is left to close its requests.
    /// Returns their handles, to take the Requests down.
    pub async fn forget_frontend(&self, frontend: &str) -> Vec<String> {
        let mut inner = self.inner.lock().await;
        let ids: Vec<u64> = inner
            .holders
            .values()
            .filter(|h| h.frontend.as_deref() == Some(frontend))
            .map(|h| h.id)
            .collect();
        let mut handles = Vec::new();
        for id in ids {
            if let Some(holder) = self.remove_holder(&mut inner, id) {
                tracing::info!(
                    "inhibit: the portal frontend left; let go of {}",
                    holder.describe()
                );
                handles.push(holder.handle);
            }
        }
        if !handles.is_empty() {
            self.save(&inner);
            self.publish_holders(&inner);
        }
        handles
    }

    /// Removes a holder: out of the store first, then out of the list.
    fn remove_holder(&self, inner: &mut Inner, id: u64) -> Option<Holder> {
        let holder = inner.holders.remove(&id)?;
        for kind in &holder.kinds {
            if holder.held.contains_key(kind) {
                self.store.remove(&Holder::fd_name(id, *kind));
            }
        }
        Some(holder)
    }

    /// Takes `kinds` away from every holder (logind would refuse an action
    /// otherwise); a holder left with nothing goes. Returns the apps let go
    /// of, and the handles of the holders that went.
    fn release(&self, inner: &mut Inner, kinds: &[Kind], why: &str) -> (Vec<String>, Vec<String>) {
        let mut apps = Vec::new();
        let mut gone = Vec::new();
        let ids: Vec<u64> = inner
            .holders
            .values()
            .filter(|h| h.kinds.iter().any(|k| kinds.contains(k)))
            .map(|h| h.id)
            .collect();
        for id in ids {
            let Some(holder) = inner.holders.get_mut(&id) else {
                continue;
            };
            tracing::info!(
                "inhibit: {why}: let go of {}'s {}",
                holder.describe(),
                kinds
                    .iter()
                    .filter(|k| holder.kinds.contains(k))
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            apps.push(holder.app.clone());
            holder.kinds.retain(|k| !kinds.contains(k));
            for kind in kinds {
                if holder.held.remove(kind).is_some() {
                    self.store.remove(&Holder::fd_name(id, *kind));
                }
            }
            if holder.kinds.is_empty() {
                if let Some(holder) = self.remove_holder(inner, id) {
                    gone.push(holder.handle);
                }
            }
        }
        if !apps.is_empty() {
            self.save(inner);
            self.publish_holders(inner);
        }
        (apps, gone)
    }

    fn forget_requests(&self, handles: Vec<String>) {
        if let Some(portal) = self.portal.get() {
            for handle in handles {
                tokio::spawn(portal.forget_request(handle));
            }
        }
    }

    /// Before a critical battery suspends: apps' sleep inhibitors would make
    /// logind refuse it.
    pub async fn release_for_battery(&self) {
        let mut inner = self.inner.lock().await;
        let (_, gone) = self.release(&mut inner, &[Kind::Sleep], "critical battery");
        drop(inner);
        self.forget_requests(gone);
    }

    // ---- the lock ----

    /// A sink for the session's lock state that applies the changes one at
    /// a time, in order.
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

    /// Locked, idle inhibitors go; unlocked, they are taken again. Monitors
    /// are told `screensaver-active`.
    pub async fn set_locked(&self, locked: bool) {
        let mut inner = self.inner.lock().await;
        if inner.locked == locked {
            return;
        }
        inner.locked = locked;
        let ids: Vec<u64> = inner.holders.keys().copied().collect();
        for id in ids {
            let Some(holder) = inner.holders.get_mut(&id) else {
                continue;
            };
            if !holder.kinds.contains(&Kind::Idle) {
                continue;
            }
            if locked {
                if holder.held.remove(&Kind::Idle).is_some() {
                    self.store.remove(&Holder::fd_name(id, Kind::Idle));
                }
            } else if !holder.held.contains_key(&Kind::Idle) {
                match self
                    .logind
                    .take(Kind::Idle, &holder.app, &holder.reason)
                    .await
                {
                    Ok(held) => {
                        self.store.store(&Holder::fd_name(id, Kind::Idle), &held);
                        holder.held.insert(Kind::Idle, held);
                    }
                    Err(err) => tracing::warn!(
                        "inhibit: cannot take {}'s idle inhibitor again after unlocking: {err}",
                        holder.describe()
                    ),
                }
            }
        }
        self.publish_holders(&inner);
        self.tell_all(&inner);
    }

    // ---- monitors ----

    /// A new monitor, told the state once the frontend has its session: the
    /// frontend exports it only after `CreateMonitor` replies, and drops a
    /// `StateChanged` for a session it does not know yet.
    pub async fn add_monitor(
        self: &Arc<Self>,
        session: String,
        frontend: Option<String>,
        app_id: String,
    ) {
        let mut inner = self.inner.lock().await;
        inner.monitors.insert(
            session.clone(),
            Monitor {
                frontend,
                app_id,
                answered: true,
            },
        );
        self.save(&inner);
        drop(inner);
        let this = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(FIRST_STATE_AFTER).await;
            let inner = this.inner.lock().await;
            if inner.monitors.contains_key(&session) {
                this.tell(&inner, session);
            }
        });
    }

    pub async fn remove_monitor(&self, session: &str) {
        let mut inner = self.inner.lock().await;
        if inner.monitors.remove(session).is_some() {
            self.save(&inner);
            if inner.all_answered() {
                self.answers.notify_waiters();
            }
        }
    }

    /// An app answered query-end (through `frontend`, the call's sender).
    pub async fn query_end_response(&self, session: &str, frontend: Option<&str>) {
        let mut inner = self.inner.lock().await;
        let Some(monitor) = inner.monitors.get_mut(session) else {
            return;
        };
        if monitor.frontend.is_some() && monitor.frontend.as_deref() != frontend {
            tracing::warn!(
                "inhibit: QueryEndResponse for {session} from another connection; ignored"
            );
            return;
        }
        monitor.answered = true;
        if inner.all_answered() {
            self.answers.notify_waiters();
        }
    }

    /// Asks every monitor's app before the session ends, waits for their
    /// answers (or [`QUERY_END_WAIT`]) and then [`QUERY_END_GRACE`] for the
    /// inhibits they add, and returns the apps that asked to finish first:
    /// `{ askers: [holder...] }`, the `shutdown` holders. If neither
    /// [`Self::end`] nor [`Self::cancel_end`] follows within a minute (the
    /// shell went away), the session is running again.
    pub async fn query_end(self: &Arc<Self>) -> Value {
        let asked = {
            let mut inner = self.inner.lock().await;
            inner.generation += 1;
            inner.state = SessionState::QueryEnd;
            let generation = inner.generation;
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(this.ending_for).await;
                let mut inner = this.inner.lock().await;
                if inner.generation == generation && inner.state == SessionState::QueryEnd {
                    tracing::info!("inhibit: nobody went ahead or backed out; running again");
                    inner.state = SessionState::Running;
                    this.tell_all(&inner);
                }
            });
            for monitor in inner.monitors.values_mut() {
                monitor.answered = false;
            }
            self.tell_all(&inner);
            tracing::info!(
                "inhibit: asking {} app(s) before the session ends",
                inner.monitors.len()
            );
            !inner.monitors.is_empty()
        };
        let deadline = tokio::time::Instant::now() + self.query_wait;
        loop {
            let notified = self.answers.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.inner.lock().await.all_answered() {
                break;
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep_until(deadline) => break,
            }
        }
        // Only apps that were asked can be adding an inhibit.
        if asked {
            tokio::time::sleep(self.query_grace).await;
        }
        let inner = self.inner.lock().await;
        let unanswered: Vec<&str> = inner
            .monitors
            .values()
            .filter(|m| !m.answered)
            .map(|m| m.app_id.as_str())
            .collect();
        if !unanswered.is_empty() {
            tracing::debug!("inhibit: no query-end answer from {unanswered:?}");
        }
        json!({ "askers": self.askers(&inner) })
    }

    fn askers(&self, inner: &Inner) -> Vec<Value> {
        inner
            .holders
            .values()
            .filter(|h| h.kinds.contains(&Kind::Shutdown))
            .map(|h| h.to_json(inner.locked))
            .collect()
    }

    /// The palette backed out: the session is running again.
    pub async fn cancel_end(&self) {
        let mut inner = self.inner.lock().await;
        inner.generation += 1;
        if inner.state != SessionState::Running {
            inner.state = SessionState::Running;
            self.tell_all(&inner);
        }
    }

    /// The palette goes ahead ("anyway", or nobody asked): what logind would
    /// refuse `action` for is let go, and for logging out, rebooting and
    /// powering off monitors are told the session is ending. Returns the
    /// apps let go of.
    pub async fn end(self: &Arc<Self>, action: EndAction) -> Value {
        let mut inner = self.inner.lock().await;
        let why = format!("{} anyway", action.as_str());
        let (apps, gone) = self.release(&mut inner, action.blocked_by(), &why);
        if action != EndAction::Suspend {
            inner.generation += 1;
            inner.state = SessionState::Ending;
            self.tell_all(&inner);
            let generation = inner.generation;
            let this = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(this.ending_for).await;
                let mut inner = this.inner.lock().await;
                if inner.generation == generation && inner.state == SessionState::Ending {
                    tracing::info!("inhibit: the session did not end; running again");
                    inner.state = SessionState::Running;
                    this.tell_all(&inner);
                }
            });
        }
        drop(inner);
        self.forget_requests(gone);
        json!({ "released": apps })
    }

    fn tell_all(&self, inner: &Inner) {
        for session in inner.monitors.keys() {
            self.tell(inner, session.clone());
        }
    }

    fn tell(&self, inner: &Inner, session: String) {
        if let Some(portal) = self.portal.get() {
            tokio::spawn(portal.state_changed(session, inner.locked, inner.state as u32));
        }
    }

    // ---- state ----

    fn publish_holders(&self, inner: &Inner) {
        let holders: Vec<Value> = inner
            .holders
            .values()
            .map(|h| h.to_json(inner.locked))
            .collect();
        (self.publish)(Value::Array(holders));
    }

    fn save(&self, inner: &Inner) {
        let Some(path) = &self.keep else { return };
        let saved = recover::Saved {
            next_id: inner.next_id,
            holders: inner.holders.values().map(Holder::saved).collect(),
            monitors: inner
                .monitors
                .iter()
                .map(|(session, m)| recover::SavedMonitor {
                    session: session.clone(),
                    frontend: m.frontend.clone(),
                    app_id: m.app_id.clone(),
                })
                .collect(),
        };
        if let Err(err) = recover::save(path, &saved) {
            tracing::warn!(
                "inhibit: cannot write {}: {err}; a restart will let apps' inhibitors go",
                path.display()
            );
        }
    }

    // ---- after a restart ----

    /// Brings back what was carried over ([`Self::carry_over`]): a holder
    /// whose frontend and app are still on the bus keeps its fds (or takes
    /// its inhibitors again when there are none); the rest are let go, and
    /// logged. Returns what the D-Bus side must export again.
    pub async fn recover(&self, bus: &dyn Bus) -> Recovered {
        let mut recovered = Recovered {
            requests: Vec::new(),
            monitors: Vec::new(),
        };
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(Pending { saved, mut fds }) = pending else {
            return recovered;
        };
        let mut inner = self.inner.lock().await;
        let mut kept = Vec::new();
        let mut next_id = saved.next_id.max(1);
        for saved in saved.holders {
            next_id = next_id.max(saved.id + 1);
            let mut held = HashMap::new();
            for kind in &saved.kinds {
                if let Some(fd) = fds
                    .remove(&Holder::fd_name(saved.id, *kind))
                    .and_then(|mut v| v.pop())
                {
                    held.insert(*kind, Box::new(fd) as Held);
                }
            }
            let mut holder = Holder {
                id: saved.id,
                handle: saved.handle,
                frontend: saved.frontend,
                app_id: saved.app_id,
                app: saved.app,
                reason: saved.reason,
                kinds: saved.kinds,
                since: saved.since,
                held,
            };
            if let Some(why) = gone(bus, holder.frontend.as_deref(), &holder.handle).await {
                tracing::info!(
                    "inhibit: after a restart, dropped {}: {why}",
                    holder.describe()
                );
                for kind in holder.kinds.clone() {
                    self.store.remove(&Holder::fd_name(holder.id, kind));
                }
                continue;
            }
            for kind in holder.kinds.clone() {
                if !holder.wants(kind, inner.locked) || holder.held.contains_key(&kind) {
                    continue;
                }
                match self.logind.take(kind, &holder.app, &holder.reason).await {
                    Ok(h) => {
                        tracing::info!(
                            "inhibit: after a restart, took {}'s {} inhibitor again (none was kept)",
                            holder.describe(),
                            kind.as_str()
                        );
                        self.store.store(&Holder::fd_name(holder.id, kind), &h);
                        holder.held.insert(kind, h);
                    }
                    Err(err) => tracing::warn!(
                        "inhibit: after a restart, cannot take {}'s {} inhibitor again: {err}",
                        holder.describe(),
                        kind.as_str()
                    ),
                }
            }
            kept.push(format!(
                "{} ({})",
                holder.describe(),
                holder
                    .kinds
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            recovered
                .requests
                .push((holder.handle.clone(), holder.frontend.clone()));
            inner.holders.insert(holder.id, holder);
        }
        inner.next_id = inner.next_id.max(next_id);
        for monitor in saved.monitors {
            if let Some(why) = gone(bus, monitor.frontend.as_deref(), &monitor.session).await {
                tracing::debug!(
                    "inhibit: after a restart, dropped the monitor {}: {why}",
                    monitor.session
                );
                continue;
            }
            recovered
                .monitors
                .push((monitor.session.clone(), monitor.frontend.clone()));
            inner.monitors.insert(
                monitor.session,
                Monitor {
                    frontend: monitor.frontend,
                    app_id: monitor.app_id,
                    answered: true,
                },
            );
        }
        // Whatever is left in the store has nobody to stand for.
        for name in fds.keys() {
            tracing::debug!("inhibit: after a restart, an fd nothing stands for: {name}");
            self.store.remove(name);
        }
        drop(fds);
        if !kept.is_empty() {
            tracing::info!(
                "inhibit: recovered {} holder(s) after a restart: {}",
                kept.len(),
                kept.join(", ")
            );
        }
        self.save(&inner);
        self.publish_holders(&inner);
        recovered
    }

    /// The portal is not ours (no bus, or the name is taken): nobody can
    /// close what was carried over or recovered, so all of it is let go.
    pub async fn abandon(&self) {
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(Pending { saved, fds }) = pending {
            if !saved.holders.is_empty() {
                tracing::warn!(
                    "inhibit: no portal backend; dropped {} holder(s) from before the restart",
                    saved.holders.len()
                );
            }
            for name in fds.keys() {
                self.store.remove(name);
            }
        }
        let mut inner = self.inner.lock().await;
        let ids: Vec<u64> = inner.holders.keys().copied().collect();
        for id in ids {
            if let Some(holder) = self.remove_holder(&mut inner, id) {
                tracing::warn!(
                    "inhibit: no portal backend; let go of {}",
                    holder.describe()
                );
            }
        }
        inner.monitors.clear();
        self.save(&inner);
        self.publish_holders(&inner);
    }
}

/// Why a request or session from before a restart has nobody left to close
/// it, if so: its frontend restarted, or its app left the bus.
async fn gone(bus: &dyn Bus, frontend: Option<&str>, path: &str) -> Option<String> {
    if let Some(frontend) = frontend {
        if !bus.has_owner(frontend).await {
            return Some("the portal frontend restarted".into());
        }
    }
    match sender_of(path) {
        Some(sender) if !bus.has_owner(&sender).await => Some("the app has left the bus".into()),
        Some(_) => None,
        None => Some("its handle names no app".into()),
    }
}

/// The app's unique name in a request or session handle:
/// `/org/freedesktop/portal/desktop/request/1_42/token` is `:1.42`.
pub fn sender_of(path: &str) -> Option<String> {
    let mut parts = path.trim_start_matches('/').split('/');
    let prefix = ["org", "freedesktop", "portal", "desktop"];
    for want in prefix {
        if parts.next()? != want {
            return None;
        }
    }
    match parts.next()? {
        "request" | "session" => {}
        _ => return None,
    }
    let sender = parts.next()?;
    parts.next()?;
    if sender.is_empty() {
        return None;
    }
    Some(format!(":{}", sender.replace('_', ".")))
}

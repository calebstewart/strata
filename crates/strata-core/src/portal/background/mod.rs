//! `org.freedesktop.impl.portal.Background` (#297): which apps have windows,
//! the card for an app found running in the background, and the list of
//! those apps in the overlay.
//!
//! Most of it is the frontend's (xdg-desktop-portal 1.22, checked in its
//! source, `src/background.c`). It finds the running Flatpak instances under
//! `$XDG_RUNTIME_DIR/.flatpak` and asks this backend which apps have windows
//! ([`Background::app_states`]), again on each `RunningApplicationsChanged`.
//! It asks about an instance with no window and no stored `background`
//! permission with `NotifyBackground`. It stores the answer, and kills
//! instances whose app is forbidden. It publishes the instances in the
//! background, with the message each set with `SetStatus`, as
//! `BackgroundApps` on `org.freedesktop.background.Monitor`. An app's own
//! `RequestBackground` is asked with the Access card (#291), not here, and
//! only when the stored answer is `ask`: with none, it is allowed.
//! `EnableAutostart` is deprecated and the frontend no longer calls it;
//! strata doesn't serve it.
//!
//! **App states.** A window's app is the Flatpak its process runs in (the
//! `[Application] name` of `/proc/<pid>/root/.flatpak-info`, as the
//! frontend identifies apps), else its class. Matching by class alone would
//! miss a Flatpak whose class is not its app id, and the frontend would then
//! take an open app for one in the background, and could kill it. An X11
//! window's pid is the one the app gave, which in a sandbox is its pid
//! there: such a window counts for its class and for every Flatpak with a
//! process of that pid in its sandbox. An app counted that never had the
//! window is only not asked about; one missed could be killed.
//!
//! **The card** ([`KIND`]) answers with `result`: 0 forbids (the frontend
//! stores "no" and kills the instance), 1 allows, 2 allows this instance.
//! Anything but a choice (Esc, closed, no shell) is 2, so nothing is killed
//! or stored unless chosen.
//!
//! **Stopping** ([`Background::stop`]) an instance listed in the `background`
//! part: SIGTERM to every process in it (those whose `.flatpak-info` has its
//! `instance-id`), then SIGKILL to those left after [`STOP_GRACE`]. That
//! leaves the app's permission alone.
//!
//! **Window changes** ([`Background::follow`]) are Hyprland's `openwindow`,
//! `closewindow` and `activewindowv2`, coalesced over [`SETTLE`] into one
//! `RunningApplicationsChanged`. The D-Bus side is [`dbus`]; this module
//! never touches a bus.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Map, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::mpsc;

use super::dialog::{Answer, Ask, Dialogs};
use crate::hypr::events::Signal;
use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The card's kind in the `portalDialogs` part.
pub const KIND: &str = "background";

/// `GetAppState`'s values.
pub const STATE_BACKGROUND: u32 = 0;
pub const STATE_RUNNING: u32 = 1;
pub const STATE_ACTIVE: u32 = 2;

/// `NotifyBackground`'s `result`.
pub const FORBID: u32 = 0;
pub const ALLOW: u32 = 1;
pub const ALLOW_ONCE: u32 = 2;

/// How long a burst of window events has to settle before the frontend is
/// told.
pub const SETTLE: Duration = Duration::from_millis(250);

/// How long a stopped instance has to quit before it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(5);

/// The Hyprland events that change an app's state.
const WINDOW_EVENTS: [&str; 3] = ["openwindow", "closewindow", "activewindowv2"];

/// A window, as far as app states go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub pid: i64,
    pub class: String,
    pub focused: bool,
    /// X11: `pid` may be a pid in the app's sandbox.
    pub xwayland: bool,
}

/// The windows on screen (Hyprland's clients in the daemon).
pub trait Windows: Send + Sync {
    fn list(&self) -> BoxFuture<'_, Result<Vec<Window>, String>>;
}

/// Flatpak's processes (`/proc` in the daemon).
pub trait Sandbox: Send + Sync {
    /// The Flatpak app `pid` runs in, if any.
    fn app_of(&self, pid: i64) -> Option<String>;
    /// Whether the Flatpak `pid` runs in has every device
    /// (`--device=all`), `/dev/video*` among them.
    fn all_devices(&self, _pid: i64) -> bool {
        false
    }
    /// The Flatpak apps with a process whose pid in its own sandbox is
    /// `pid`.
    fn apps_with_inner_pid(&self, pid: i64) -> Vec<String>;
    /// The processes of the instance `instance`.
    fn processes(&self, instance: &str) -> Vec<i32>;
    /// Sends `signal` to `pid`; false when it is gone or not ours.
    fn signal(&self, pid: i32, signal: i32) -> bool;
}

/// What the core asks of the D-Bus side.
pub trait Emitter: Send + Sync {
    /// Emits `RunningApplicationsChanged`.
    fn changed(&self) -> BoxFuture<'_, ()>;
}

/// One entry of the frontend's `BackgroundApps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    pub app_id: String,
    pub instance: String,
    /// The app's `SetStatus` message, or empty.
    pub message: String,
}

#[derive(Default)]
struct Inner {
    apps: Vec<App>,
    stopping: HashSet<String>,
}

pub struct Background {
    hub: Arc<StateHub>,
    windows: Arc<dyn Windows>,
    sandbox: Arc<dyn Sandbox>,
    emitter: OnceLock<Arc<dyn Emitter>>,
    inner: Mutex<Inner>,
}

impl Background {
    pub fn new(
        hub: Arc<StateHub>,
        windows: Arc<dyn Windows>,
        sandbox: Arc<dyn Sandbox>,
    ) -> Arc<Self> {
        let core = Arc::new(Self {
            hub,
            windows,
            sandbox,
            emitter: OnceLock::new(),
            inner: Mutex::new(Inner::default()),
        });
        core.publish(&core.lock());
        core
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        let apps: Vec<Value> = inner
            .apps
            .iter()
            .map(|a| {
                json!({
                    "appId": a.app_id,
                    "instance": a.instance,
                    "message": a.message,
                    "stopping": inner.stopping.contains(&a.instance),
                })
            })
            .collect();
        self.hub.set("background", json!({ "apps": apps }));
    }

    /// Signals go out once the backend owns its name.
    pub fn attach(&self, emitter: Arc<dyn Emitter>) {
        let _ = self.emitter.set(emitter);
    }

    /// `GetAppState`: every app with a window, 1, or 2 for the focused one.
    pub async fn app_states(&self) -> Result<BTreeMap<String, u32>, String> {
        let windows = self.windows.list().await?;
        let mut states = BTreeMap::new();
        for w in windows {
            let mut ids = Vec::new();
            if w.xwayland {
                ids.push(w.class.trim().to_owned());
                if w.pid > 0 {
                    ids.extend(self.sandbox.apps_with_inner_pid(w.pid));
                }
            } else {
                ids.push(
                    self.sandbox
                        .app_of(w.pid)
                        .unwrap_or_else(|| w.class.trim().to_owned()),
                );
            }
            let state = if w.focused {
                STATE_ACTIVE
            } else {
                STATE_RUNNING
            };
            for id in ids.into_iter().filter(|id| !id.is_empty()) {
                let entry = states.entry(id).or_insert(STATE_BACKGROUND);
                *entry = (*entry).max(state);
            }
        }
        Ok(states)
    }

    /// The frontend's `BackgroundApps` changed (empty while it is away).
    pub fn set_apps(&self, apps: Vec<App>) {
        let mut inner = self.lock();
        let listed: HashSet<&str> = apps.iter().map(|a| a.instance.as_str()).collect();
        inner.stopping.retain(|i| listed.contains(i.as_str()));
        inner.apps = apps;
        self.publish(&inner);
    }

    /// Stops instance `instance` (see the module docs). False when it has
    /// no process left to stop.
    pub fn stop(self: &Arc<Self>, instance: &str) -> Result<bool, RpcError> {
        {
            let mut inner = self.lock();
            if !inner.apps.iter().any(|a| a.instance == instance) {
                return Err(RpcError::new(
                    codes::NOT_FOUND,
                    format!("no app in the background with instance {instance}"),
                ));
            }
            if !inner.stopping.insert(instance.to_owned()) {
                return Ok(true);
            }
            self.publish(&inner);
        }
        let pids = self.sandbox.processes(instance);
        let mut sent = false;
        for pid in &pids {
            sent |= self.sandbox.signal(*pid, libc::SIGTERM);
        }
        if !sent {
            tracing::warn!("background: no process of instance {instance} to stop");
            self.done_stopping(instance);
            return Ok(false);
        }
        tracing::info!("background: stopping instance {instance}");
        let core = self.clone();
        let instance = instance.to_owned();
        tokio::spawn(async move {
            tokio::time::sleep(STOP_GRACE).await;
            // Looked up again: a pid that has gone may have been reused.
            for pid in core.sandbox.processes(&instance) {
                if core.sandbox.signal(pid, libc::SIGKILL) {
                    tracing::info!("background: killed {pid} of instance {instance}");
                }
            }
            core.done_stopping(&instance);
        });
        Ok(true)
    }

    /// The row stops saying "stopping" (the frontend drops a stopped
    /// instance on its own).
    fn done_stopping(&self, instance: &str) {
        let mut inner = self.lock();
        if inner.stopping.remove(instance) {
            self.publish(&inner);
        }
    }

    /// Tells the frontend about window changes from Hyprland's events (see
    /// the module docs), until the events end.
    pub async fn follow(self: Arc<Self>, mut events: mpsc::Receiver<Signal>) {
        while let Some(signal) = events.recv().await {
            if !changes_apps(&signal) {
                continue;
            }
            tokio::time::sleep(SETTLE).await;
            // The rest of the burst.
            while events.try_recv().is_ok() {}
            if let Some(emitter) = self.emitter.get() {
                emitter.changed().await;
            }
        }
    }
}

/// Whether a Hyprland signal may change an app's state. Reconnecting counts:
/// windows may have come and gone meanwhile.
fn changes_apps(signal: &Signal) -> bool {
    match signal {
        Signal::Connected => true,
        Signal::Event(e) => WINDOW_EVENTS.contains(&e.name.as_str()),
        Signal::Disconnected => false,
    }
}

/// The card for `NotifyBackground`.
pub fn ask(app_id: String, name: String) -> Ask {
    Ask {
        kind: KIND.into(),
        app_id,
        parent: String::new(),
        body: json!({ "name": name }),
    }
}

/// The `result` for the shell's answer: its choice when it answered 0 with
/// one, else [`ALLOW_ONCE`].
pub fn result(answer: &Answer) -> u32 {
    if answer.response != 0 {
        return ALLOW_ONCE;
    }
    let chosen = answer.results.get("result").and_then(Value::as_u64);
    match chosen.and_then(|r| u32::try_from(r).ok()) {
        Some(r @ (FORBID | ALLOW | ALLOW_ONCE)) => r,
        _ => ALLOW_ONCE,
    }
}

/// Asks with the card and returns the `result`.
pub async fn notify(dialogs: &Dialogs, app_id: String, name: String) -> u32 {
    let answer = dialogs.ask(ask(app_id, name)).await;
    result(&answer)
}

/// The entries of `BackgroundApps`, an `aa{sv}`, as JSON objects; those with
/// no `instance` are dropped (they cannot be stopped or told apart).
pub fn apps(entries: Vec<Map<String, Value>>) -> Vec<App> {
    let text = |e: &Map<String, Value>, k: &str| {
        e.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    entries
        .iter()
        .map(|e| App {
            app_id: text(e, "app_id"),
            instance: text(e, "instance"),
            message: text(e, "message"),
        })
        .filter(|a| !a.instance.is_empty())
        .collect()
}

/// A `.flatpak-info` file's `[Application] name` and `[Instance]
/// instance-id`.
pub fn flatpak_info(text: &str) -> (Option<String>, Option<String>) {
    let mut section = "";
    let (mut name, mut instance) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s;
        } else if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            match (section, k.trim()) {
                ("Application", "name") if !v.is_empty() => name = Some(v.to_owned()),
                ("Instance", "instance-id") if !v.is_empty() => instance = Some(v.to_owned()),
                _ => {}
            }
        }
    }
    (name, instance)
}

/// Whether a `.flatpak-info` file's `[Context] devices` has `all`. It is
/// the running instance's, so the user's overrides count.
///
/// Conditions (`if:all:<condition>`) are not evaluated: Flatpak writes them
/// unevaluated, always after a bare `all`, and which hold depends on its
/// version (1.18.6 grants on `!has-input-device`, though it has that). Such
/// an app counts as having every device, since it may.
pub fn flatpak_all_devices(text: &str) -> bool {
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s;
        } else if let Some((k, v)) = line.split_once('=') {
            if section == "Context" && k.trim() == "devices" {
                return v.split(';').any(|d| d.trim() == "all");
            }
        }
    }
    false
}

/// A process's pid in its innermost pid namespace, from `/proc/<pid>/status`
/// (`NSpid:`, outermost first), only when it is in a namespace of its own.
pub fn inner_pid(status: &str) -> Option<i64> {
    let line = status.lines().find_map(|l| l.strip_prefix("NSpid:"))?;
    let pids: Vec<&str> = line.split_whitespace().collect();
    if pids.len() < 2 {
        return None;
    }
    pids.last()?.parse().ok()
}

/// The daemon's [`Sandbox`]: `/proc`.
pub struct Proc;

impl Proc {
    fn pids() -> impl Iterator<Item = i32> {
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
    }

    fn info(pid: i64) -> Option<String> {
        std::fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok()
    }
}

impl Sandbox for Proc {
    fn app_of(&self, pid: i64) -> Option<String> {
        if pid <= 0 {
            return None;
        }
        flatpak_info(&Self::info(pid)?).0
    }

    fn all_devices(&self, pid: i64) -> bool {
        pid > 0 && Self::info(pid).is_some_and(|t| flatpak_all_devices(&t))
    }

    fn apps_with_inner_pid(&self, pid: i64) -> Vec<String> {
        let mut apps: Vec<String> = Self::pids()
            .filter(|p| {
                std::fs::read_to_string(format!("/proc/{p}/status"))
                    .is_ok_and(|s| inner_pid(&s) == Some(pid))
            })
            .filter_map(|p| flatpak_info(&Self::info(i64::from(p))?).0)
            .collect();
        apps.sort();
        apps.dedup();
        apps
    }

    fn processes(&self, instance: &str) -> Vec<i32> {
        Self::pids()
            .filter(|pid| {
                Self::info(i64::from(*pid))
                    .is_some_and(|t| flatpak_info(&t).1.as_deref() == Some(instance))
            })
            .collect()
    }

    fn signal(&self, pid: i32, signal: i32) -> bool {
        // SAFETY: kill(2) takes plain integers and touches no memory.
        pid > 0 && unsafe { libc::kill(pid, signal) } == 0
    }
}

/// The daemon's [`Windows`]: Hyprland's clients.
pub struct Hyprland(pub crate::hypr::Hypr);

impl Windows for Hyprland {
    fn list(&self) -> BoxFuture<'_, Result<Vec<Window>, String>> {
        Box::pin(async move {
            let clients = self.0.clients().await.map_err(|e| e.to_string())?;
            Ok(clients
                .into_iter()
                .filter(|c| c.mapped)
                .map(|c| Window {
                    pid: c.pid,
                    class: c.class,
                    focused: c.focus_history == 0,
                    xwayland: c.xwayland,
                })
                .collect())
        })
    }
}

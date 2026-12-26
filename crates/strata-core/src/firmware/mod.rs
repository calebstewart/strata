//! Firmware update notices (#437): one low-urgency notification for each
//! new firmware release fwupd offers ("System Firmware 0.0.3.8"), whose
//! Update runs `fwupdmgr update` in the user's terminal. A notice and a
//! hand-off, not an update manager: fwupdmgr asks which device to update,
//! says why it refuses (on battery below fwupd's threshold, say), and its
//! polkit prompt, when there is one, is strata's agent's (`polkit`: the
//! terminal is in the user's display session, which the agent is
//! registered for). fwupd asks no password for a signed LVFS release.
//!
//! **What is asked.** fwupd's daemon on the system bus
//! (`org.freedesktop.fwupd`, [`dbus`]): its devices, and for each updatable
//! one its upgrades, of which the newest is the one announced. The
//! metadata is fwupd's own: its refresh timer (`fwupd-refresh.timer`, which
//! NixOS's `services.fwupd` turns on) downloads it, and the daemon then
//! says `Changed`. strata looks [`SETTLE`] after the last `Changed`,
//! [`FIRST_CHECK`] after it starts, and every [`DAILY`]. A `Changed` within
//! [`QUIET`] of a look of strata's own is taken as caused by it (asking
//! may start the daemon), not as new metadata.
//!
//! **Once per release.** What was announced is kept in the store
//! (`firmware_announced`, keyed `<appstream id>@<version>`), so a restart
//! does not announce it again, and two identical devices share one notice.
//! A release still offered keeps its row fresh; one fwupd has not offered
//! for [`FORGET_MS`] is dropped. A newer release for a device whose notice
//! is still open replaces it.
//!
//! **Security only** (`firmware.securityOnly`): only releases fwupd lists
//! issues for (CVE or vendor advisory ids). Off by default: most BIOS
//! releases list none.
//!
//! **Without fwupd** (not installed, not running, no system bus) strata
//! says so once in the log and stays quiet: no notice, and later failures
//! only at debug level, until fwupd answers again.

pub mod dbus;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::config::{FirmwareConfig, TerminalConfig};
use crate::notifications::{Action, Incoming, Notifications, Outcome, Sink, Source, Urgency};
use crate::polkit::helper::BoxFuture;
use crate::spawn::Spawner;
use crate::store::Store;

/// The notices' app.
pub const APP: &str = "Firmware";

/// The notices' icon, from the icon theme.
const ICON: &str = "software-update-available";

/// The notice's action (and its click, `default`).
pub const UPDATE: &str = "update";

/// How long after strata-core starts it first asks fwupd: not in the rush
/// of the login.
pub const FIRST_CHECK: Duration = Duration::from_secs(120);

/// How often strata asks fwupd without a `Changed` from it.
pub const DAILY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long after fwupd's last `Changed` strata asks: a refresh changes
/// several remotes, one after the other.
pub const SETTLE: Duration = Duration::from_secs(30);

/// A `Changed` this soon after strata asked is the daemon starting or
/// settling because of it, not new metadata.
pub const QUIET: Duration = Duration::from_secs(60);

/// A release fwupd has not offered for this long is forgotten (unix ms).
pub const FORGET_MS: i64 = 180 * 24 * 60 * 60 * 1000;

/// The most security ids a notice names before "and N more".
const ISSUES_SHOWN: usize = 3;

/// The newest upgrade fwupd offers for one device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Upgrade {
    /// fwupd's id for the device.
    pub device_id: String,
    /// The device's name ("System Firmware"), or "".
    pub device: String,
    /// The device's vendor ("Framework"), or "".
    pub vendor: String,
    /// The version installed, or "".
    pub current: String,
    /// The release's AppStream id, or "".
    pub appstream_id: String,
    /// The release's name ("Laptop 13 BIOS"), or "".
    pub name: String,
    pub version: String,
    /// The release's one-line summary, or "".
    pub summary: String,
    /// Security issues it fixes: CVE or vendor advisory ids.
    pub issues: Vec<String>,
}

impl Upgrade {
    /// What makes the release one: its AppStream id (the device's id
    /// without one) and its version.
    pub fn key(&self) -> String {
        let id = if self.appstream_id.is_empty() {
            &self.device_id
        } else {
            &self.appstream_id
        };
        format!("{id}@{}", self.version)
    }

    pub fn security(&self) -> bool {
        !self.issues.is_empty()
    }

    /// The device as the notice names it: "Framework System Firmware",
    /// without saying the vendor twice.
    fn device_label(&self) -> String {
        let name = if self.device.is_empty() {
            self.name.as_str()
        } else {
            self.device.as_str()
        };
        let name = if name.is_empty() { "A device" } else { name };
        if self.vendor.is_empty() || name.to_lowercase().contains(&self.vendor.to_lowercase()) {
            name.to_owned()
        } else {
            format!("{} {name}", self.vendor)
        }
    }
}

/// What the notices need of fwupd.
pub trait Fwupd: Send + Sync {
    /// Each updatable device's newest upgrade. Err when fwupd cannot be
    /// asked at all (not installed, not running, no system bus), with why.
    fn upgrades(&self) -> BoxFuture<'_, Result<Vec<Upgrade>, String>>;
}

/// The wall clock in unix ms (a fake in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// How Update opens its terminal.
pub struct Launcher {
    pub terminal: TerminalConfig,
    pub spawner: Arc<dyn Spawner>,
    pub fwupdmgr: String,
}

struct Inner {
    /// Open notices: notification id → device id.
    open: HashMap<u32, String>,
    /// The last look could not ask fwupd (said once in the log).
    unreachable: bool,
}

pub struct Firmware {
    security_only: bool,
    router: Arc<Notifications>,
    store: Store,
    launcher: Launcher,
    clock: Clock,
    inner: Mutex<Inner>,
    sink: Sink,
    outcomes: Mutex<Option<mpsc::UnboundedReceiver<(u32, Outcome)>>>,
}

impl Firmware {
    pub fn new(
        config: &FirmwareConfig,
        router: Arc<Notifications>,
        store: Store,
        launcher: Launcher,
    ) -> Arc<Self> {
        Self::with_clock(config, router, store, launcher, Arc::new(now_ms))
    }

    pub fn with_clock(
        config: &FirmwareConfig,
        router: Arc<Notifications>,
        store: Store,
        launcher: Launcher,
        clock: Clock,
    ) -> Arc<Self> {
        let (sink, outcomes) = mpsc::unbounded_channel();
        Arc::new(Self {
            security_only: config.security_only,
            router,
            store,
            launcher,
            clock,
            inner: Mutex::new(Inner {
                open: HashMap::new(),
                unreachable: false,
            }),
            sink,
            outcomes: Mutex::new(Some(outcomes)),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Asks fwupd and announces what is new. Returns the notices sent.
    pub async fn check(&self, fwupd: &dyn Fwupd) -> Vec<u32> {
        match fwupd.upgrades().await {
            Ok(upgrades) => {
                let was = std::mem::replace(&mut self.lock().unreachable, false);
                if was {
                    tracing::info!("firmware: fwupd answers again");
                }
                self.announce(&upgrades)
            }
            Err(err) => {
                let was = std::mem::replace(&mut self.lock().unreachable, true);
                if was {
                    tracing::debug!("firmware: still cannot ask fwupd: {err}");
                } else {
                    tracing::info!(
                        "firmware: cannot ask fwupd ({err}); no firmware notices until it answers"
                    );
                }
                Vec::new()
            }
        }
    }

    /// Announces each release in `upgrades` not announced before (only
    /// security fixes with `securityOnly`), and remembers it.
    pub fn announce(&self, upgrades: &[Upgrade]) -> Vec<u32> {
        let now = (self.clock)();
        let mut sent = Vec::new();
        for upgrade in upgrades {
            if upgrade.version.is_empty() || (self.security_only && !upgrade.security()) {
                continue;
            }
            let key = upgrade.key();
            match self.seen(&key, now) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(err) => {
                    // Announcing without remembering would repeat it.
                    tracing::warn!("firmware: cannot read what was announced: {err}");
                    return sent;
                }
            }
            let mut n = notice(upgrade);
            let mut inner = self.lock();
            n.replaces = inner
                .open
                .iter()
                .find(|(_, device)| **device == upgrade.device_id)
                .map(|(id, _)| *id);
            match self.router.notify(n, Some(self.sink.clone())) {
                Ok(id) => {
                    inner.open.retain(|_, device| *device != upgrade.device_id);
                    inner.open.insert(id, upgrade.device_id.clone());
                    drop(inner);
                    if let Err(err) = self.remember(&key, now) {
                        tracing::warn!("firmware: cannot remember {key}: {err}");
                    }
                    tracing::info!("firmware: announced {key}");
                    sent.push(id);
                }
                Err(err) => tracing::warn!("firmware: cannot announce {key}: {}", err.message),
            }
        }
        if let Err(err) = self.forget_old(now) {
            tracing::warn!("firmware: cannot forget old releases: {err}");
        }
        sent
    }

    /// Whether `key` was announced; if so, it is still offered now.
    fn seen(&self, key: &str, now: i64) -> rusqlite::Result<bool> {
        let conn = self.store.conn();
        let found = conn
            .query_row(
                "SELECT 1 FROM firmware_announced WHERE release = ?1",
                params![key],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if found {
            conn.execute(
                "UPDATE firmware_announced SET seen_ms = ?2 WHERE release = ?1",
                params![key, now],
            )?;
        }
        Ok(found)
    }

    fn remember(&self, key: &str, now: i64) -> rusqlite::Result<()> {
        self.store.conn().execute(
            "INSERT OR REPLACE INTO firmware_announced (release, seen_ms) VALUES (?1, ?2)",
            params![key, now],
        )?;
        Ok(())
    }

    fn forget_old(&self, now: i64) -> rusqlite::Result<usize> {
        self.store.conn().execute(
            "DELETE FROM firmware_announced WHERE seen_ms < ?1",
            params![now - FORGET_MS],
        )
    }

    /// What the user did with a notice.
    pub fn on_outcome(&self, id: u32, outcome: Outcome) {
        let device = match &outcome {
            Outcome::Action(key) if key == UPDATE || key == "default" => {
                self.lock().open.remove(&id)
            }
            Outcome::Action(_) | Outcome::Closed(_) => {
                self.lock().open.remove(&id);
                None
            }
            Outcome::Replied(_) => None,
        };
        if device.is_some() {
            self.update();
        }
    }

    /// Opens a terminal running `fwupdmgr update`, then the user's shell,
    /// so what it said stays on screen.
    pub fn update(&self) {
        let cwd = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"));
        let argv = crate::project::terminal::command_argv(
            &self.launcher.terminal,
            &cwd,
            &[self.launcher.fwupdmgr.clone(), "update".into()],
        );
        match self.launcher.spawner.spawn(&argv, &cwd) {
            Ok(pid) => tracing::info!("firmware: fwupdmgr update in a terminal (pid {pid})"),
            Err(err) => tracing::warn!("firmware: cannot open a terminal for fwupdmgr: {err}"),
        }
    }

    /// Asks fwupd at the times the module docs say, and hears what became
    /// of the notices, for the daemon's lifetime. `changes` carries fwupd's
    /// `Changed` signals.
    pub async fn run(self: Arc<Self>, fwupd: Arc<dyn Fwupd>, mut changes: mpsc::Receiver<()>) {
        let Some(mut outcomes) = self
            .outcomes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return;
        };
        // The regular look, and the one a `Changed` asks for (the last of
        // a burst decides; a burst that never ends still has the regular).
        let mut regular = Instant::now() + FIRST_CHECK;
        let mut settle: Option<Instant> = None;
        let mut last_check: Option<Instant> = None;
        let mut changes_open = true;
        loop {
            let due = settle.map_or(regular, |at| at.min(regular));
            tokio::select! {
                () = tokio::time::sleep_until(due) => {
                    self.check(fwupd.as_ref()).await;
                    let now = Instant::now();
                    last_check = Some(now);
                    regular = now + DAILY;
                    settle = None;
                }
                change = changes.recv(), if changes_open => {
                    if change.is_none() {
                        changes_open = false;
                        continue;
                    }
                    let now = Instant::now();
                    if !last_check.is_some_and(|at| now.duration_since(at) < QUIET) {
                        settle = Some(now + SETTLE);
                    }
                }
                outcome = outcomes.recv() => {
                    let Some((id, outcome)) = outcome else { return };
                    self.on_outcome(id, outcome);
                }
            }
        }
    }
}

/// The notice for `upgrade`.
pub fn notice(upgrade: &Upgrade) -> Incoming {
    let mut lines = Vec::new();
    if !upgrade.summary.is_empty() {
        lines.push(upgrade.summary.clone());
    }
    if !upgrade.current.is_empty() {
        lines.push(format!("Installed: {}", upgrade.current));
    }
    if upgrade.security() {
        let shown: Vec<&str> = upgrade
            .issues
            .iter()
            .take(ISSUES_SHOWN)
            .map(String::as_str)
            .collect();
        let more = upgrade.issues.len().saturating_sub(ISSUES_SHOWN);
        let mut line = format!("Security fixes: {}", shown.join(", "));
        if more > 0 {
            line.push_str(&format!(" and {more} more"));
        }
        lines.push(line);
    }
    lines.push("Update runs fwupdmgr update in a terminal.".into());
    let action = |key: &str| Action {
        key: key.into(),
        label: "Update".into(),
    };
    Incoming {
        app: APP.into(),
        summary: format!("{} {}", upgrade.device_label(), upgrade.version),
        body: lines.join("\n"),
        urgency: Urgency::Low,
        source: Source::System,
        actions: vec![action("default"), action(UPDATE)],
        app_icon: Some(ICON.into()),
        ..Incoming::default()
    }
}

//! Location (#431): apps that ask where you are get an answer, through
//! GeoClue, and the `location` part says whether they may and whether one
//! is reading it.
//!
//! **Two ways in.** A Flatpak asks the Location portal. xdg-desktop-portal
//! has no backend for it: the frontend is itself a GeoClue client and asks
//! the user through `impl.portal.Access`, which is strata's Access card
//! (crate::portal::access), keeping the answer in the permission store's
//! `location` table (revoked from the palette's Permissions mode). An
//! unsandboxed app goes to GeoClue directly, and GeoClue lets it through
//! without asking anyone: it has no reliable way to tell host apps apart.
//! One that uses the portal instead is not asked either, but the frontend
//! records its use there as an answer (docs/permissions.md).
//!
//! **strata-core is GeoClue's agent** (`strata`, [`dbus`]), which GeoClue
//! needs before it serves anyone when agents are whitelisted. The agent
//! does two things: its `MaxAccuracyLevel` is the one switch over every
//! app ([`Location::set`]: EXACT when on, NONE when off), kept in the
//! store; and its `AuthorizeApp`, which GeoClue calls only for a Flatpak
//! that talks to GeoClue itself rather than through the portal, asks on
//! the Access card, every time.
//!
//! **Who is reading it** goes to the `capture` part's `location` use, for
//! the privacy mark. GeoClue's `InUse` says whether anyone is. Naming the
//! app is best effort, from two places:
//!
//! - The portal rewrites an app's entry in the `location` table, with a
//!   new last-use time, on every start it allows. An app whose time moved
//!   within [`LEAD`] before (or while) the location is in use is named
//!   ([`Location::stamps`]).
//! - GeoClue's client objects carry each client's self-declared desktop
//!   id, read while the location is in use ([`dbus`]). The portal's own
//!   client (`xdg-desktop-portal`) is left out: the table names its apps.
//!
//! Names stay until GeoClue says nothing is in use: an app that stopped
//! while another goes on stays named until then.
//!
//! **Night light and weather** may take their place from GeoClue too
//! (`programs.strata.location = "geoclue"`): strata-core asks for one fix
//! at city accuracy as client `strata` and stops ([`dbus::locate`]), again
//! every [`RELOCATE`].

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::capture;
use crate::state::StateHub;
use crate::store::Store;

/// The part's name.
pub const PART: &str = "location";
/// The agent's id, which GeoClue matches against its whitelist.
pub const AGENT_ID: &str = "strata";
/// The desktop id strata-core's own GeoClue client goes by.
pub const CLIENT_ID: &str = "strata";
/// The frontend's desktop id as a GeoClue client.
pub const PORTAL_ID: &str = "xdg-desktop-portal";
/// The permission store's table and id the frontend keeps answers under.
pub const TABLE: &str = "location";

/// GeoClue's accuracy levels (`GClueAccuracyLevel`).
pub const NONE: u32 = 0;
pub const CITY: u32 = 4;
pub const EXACT: u32 = 8;

/// How long before GeoClue says the location is in use a portal start
/// still names its app: the frontend writes the table first, then starts.
pub const LEAD: Duration = Duration::from_secs(30);
/// How often night light's and the weather's place is asked for again.
pub const RELOCATE: Duration = Duration::from_secs(60 * 60);
/// How soon a failed fix is tried again.
pub const RETRY: Duration = Duration::from_secs(5 * 60);

/// Told a new fix: latitude and longitude, in degrees.
pub type Located = Arc<dyn Fn(f64, f64) + Send + Sync>;

struct Inner {
    /// GeoClue is there to be asked (false once the bus says it has no
    /// such service): the tile drops out without it.
    installed: bool,
    /// The agent is registered with GeoClue.
    available: bool,
    /// Why it is not, for the tile.
    error: Option<String>,
    enabled: bool,
    in_use: bool,
    /// When the location last came into use.
    since: Option<Instant>,
    /// Each app's last-use time in the `location` table, as last read.
    stamps: HashMap<String, String>,
    /// Apps whose time moved, and when that was seen.
    started: Vec<(String, Instant)>,
    /// The desktop ids of GeoClue's active clients, the portal's left out.
    hosts: Vec<String>,
    /// What capture was last told.
    told: Option<Vec<String>>,
    shown: Value,
}

pub struct Location {
    hub: Arc<StateHub>,
    store: Option<Store>,
    capture: Option<mpsc::UnboundedSender<capture::Input>>,
    inner: Mutex<Inner>,
    /// The switch, for the agent's `MaxAccuracyLevel`.
    switch: watch::Sender<bool>,
}

impl Location {
    pub fn new(
        hub: Arc<StateHub>,
        store: Option<Store>,
        capture: Option<mpsc::UnboundedSender<capture::Input>>,
    ) -> Arc<Self> {
        let enabled = store.as_ref().and_then(load).unwrap_or(true);
        let service = Arc::new(Self {
            hub,
            store,
            capture,
            inner: Mutex::new(Inner {
                installed: true,
                available: false,
                error: None,
                enabled,
                in_use: false,
                since: None,
                stamps: HashMap::new(),
                started: Vec::new(),
                hosts: Vec::new(),
                told: None,
                shown: Value::Null,
            }),
            switch: watch::channel(enabled).0,
        });
        service.publish(&mut service.lock());
        service
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The part's current value.
    pub fn get(&self) -> Value {
        self.lock().shown.clone()
    }

    pub fn enabled(&self) -> bool {
        self.lock().enabled
    }

    /// The agent's `MaxAccuracyLevel`.
    pub fn max_accuracy(&self) -> u32 {
        if self.enabled() {
            EXACT
        } else {
            NONE
        }
    }

    /// Follows the switch.
    pub fn watch(&self) -> watch::Receiver<bool> {
        self.switch.subscribe()
    }

    /// `location.set`: lets apps have the location, or not, until set
    /// again. Returns the part.
    pub fn set(&self, enabled: bool) -> Result<Value, RpcError> {
        let mut inner = self.lock();
        if inner.enabled != enabled {
            inner.enabled = enabled;
            tracing::info!("location {}", if enabled { "on" } else { "off" });
            if let Some(store) = &self.store {
                save(store, enabled);
            }
            self.switch.send_replace(enabled);
        }
        self.publish(&mut inner);
        Ok(inner.shown.clone())
    }

    /// The agent is registered, or why it is not.
    pub fn set_status(&self, available: bool, error: Option<String>) {
        self.status(true, available, error);
    }

    /// The bus has no GeoClue to start.
    pub fn set_missing(&self) {
        self.status(false, false, Some("GeoClue is not installed".into()));
    }

    fn status(&self, installed: bool, available: bool, error: Option<String>) {
        let mut inner = self.lock();
        inner.installed = installed || available;
        inner.available = available;
        inner.error = if available { None } else { error };
        if !available {
            inner.in_use = false;
            inner.since = None;
            inner.hosts.clear();
        }
        self.publish(&mut inner);
    }

    /// GeoClue's `InUse`, as of `now`.
    pub fn set_in_use(&self, in_use: bool, now: Instant) {
        let mut inner = self.lock();
        if inner.in_use == in_use {
            return;
        }
        inner.in_use = in_use;
        if in_use {
            inner.since = Some(now);
        } else {
            inner.since = None;
            inner.hosts.clear();
        }
        // A start just before the location left use may be the one that
        // brings it back: those within LEAD stay.
        Self::prune(&mut inner, now);
        self.publish(&mut inner);
    }

    /// The desktop ids of GeoClue's active clients.
    pub fn set_hosts(&self, mut ids: Vec<String>) {
        ids.retain(|id| !id.is_empty() && id != PORTAL_ID);
        ids.sort();
        ids.dedup();
        let mut inner = self.lock();
        if inner.hosts != ids {
            inner.hosts = ids;
            self.publish(&mut inner);
        }
    }

    /// The `location` table's entries as it is first read: what the apps'
    /// times were before strata-core looked, none of them a start.
    pub fn seed(&self, apps: &HashMap<String, Vec<String>>) {
        let mut inner = self.lock();
        inner.stamps = apps
            .iter()
            .map(|(app, values)| (app.clone(), last_used(values)))
            .collect();
    }

    /// The `location` table's entries after a change, seen at `now`: an
    /// app (not the empty id, every host app) whose last-use time moved
    /// has just started.
    pub fn stamps(&self, apps: &HashMap<String, Vec<String>>, now: Instant) {
        let mut inner = self.lock();
        let mut moved = Vec::new();
        for (app, values) in apps {
            let stamp = last_used(values);
            let before = inner.stamps.insert(app.clone(), stamp.clone());
            if !app.is_empty() && stamp != "0" && before.as_deref() != Some(stamp.as_str()) {
                moved.push(app.clone());
            }
        }
        inner.stamps.retain(|app, _| apps.contains_key(app));
        if moved.is_empty() {
            return;
        }
        for app in moved {
            inner.started.retain(|(a, _)| *a != app);
            inner.started.push((app, now));
        }
        Self::prune(&mut inner, now);
        self.publish(&mut inner);
    }

    /// Forgets the starts that name nobody: while in use, those more than
    /// [`LEAD`] before it came into use (the rest name their apps until it
    /// ends); while not, those more than LEAD ago.
    fn prune(inner: &mut Inner, now: Instant) {
        match inner.since {
            Some(since) if inner.in_use => inner.started.retain(|(_, at)| *at + LEAD >= since),
            _ => inner
                .started
                .retain(|(_, at)| now.saturating_duration_since(*at) <= LEAD),
        }
    }

    /// The apps reading the location, for capture: `None` while it is not
    /// in use.
    fn reading(inner: &Inner) -> Option<Vec<String>> {
        if !inner.in_use {
            return None;
        }
        let since = inner.since?;
        let mut apps: Vec<String> = inner
            .started
            .iter()
            .filter(|(_, at)| *at + LEAD >= since)
            .map(|(app, _)| app.clone())
            .collect();
        apps.extend(inner.hosts.iter().cloned());
        apps.sort();
        apps.dedup();
        Some(apps)
    }

    fn publish(&self, inner: &mut Inner) {
        let value = json!({
            "installed": inner.installed,
            "available": inner.available,
            "enabled": inner.enabled,
            "inUse": inner.in_use,
            "error": inner.error,
        });
        if value != inner.shown {
            inner.shown = value.clone();
            self.hub.set(PART, value);
        }
        let reading = Self::reading(inner);
        if reading != inner.told {
            if let Some(tx) = &self.capture {
                let _ = tx.send(capture::Input::Location(reading.clone()));
            }
            inner.told = reading;
        }
    }
}

/// An entry's last-use time: the frontend writes `[accuracy, time]`.
fn last_used(values: &[String]) -> String {
    match values {
        [_, time, ..] => time.clone(),
        [one] => one
            .split_once(',')
            .map(|(_, t)| t.to_owned())
            .unwrap_or_default(),
        [] => String::new(),
    }
}

fn load(store: &Store) -> Option<bool> {
    store
        .conn()
        .query_row(
            "SELECT enabled FROM location_switch WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .ok()
}

fn save(store: &Store, enabled: bool) {
    if let Err(err) = store.conn().execute(
        "INSERT INTO location_switch (id, enabled) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled",
        rusqlite::params![enabled],
    ) {
        tracing::warn!("location: cannot save the switch: {err}");
    }
}

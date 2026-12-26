//! strata's NetworkManager secret agent (#432): the palette asks for the
//! passwords NetworkManager needs.
//!
//! NetworkManager calls `GetSecrets` on its registered agents ([`dbus`])
//! when a connection needs a secret it does not have: a new Wi-Fi network
//! (`wifi.join`, crate::wifi), a saved one whose password changed or was
//! wrong, an 802.1x login, or a VPN set to ask every time. Each call is a
//! request in the `secrets` part; the palette opens on it, says so with
//! `secrets.shown`, and sends what the user typed with `secrets.respond`.
//! What to ask for comes from the connection's settings ([`fields`]), or
//! for a VPN plugin from the plugin's own auth dialog ([`vpn`]).
//!
//! **The secrets** never go in the part (every client sees parts) and are
//! never logged: `secrets.respond` reads its params by hand (see [`rpc`]),
//! and the copies held here are wiped once the reply is built. strata
//! keeps no secrets of its own: NetworkManager stores what it is given
//! (the profiles strata makes say so, crate::wifi), so a call that may not
//! ask the user (`ALLOW_INTERACTION` unset) is answered `NoSecrets` at once.
//!
//! A request ends when the user answers or cancels (`secrets.cancel`),
//! when NetworkManager calls `CancelGetSecrets` (or goes away), or when no
//! shell says it shows it within [`SHOWN_TIMEOUT`]: NetworkManager then asks
//! its next agent, or gives up, rather than wait on a prompt nobody sees.

pub mod dbus;
pub mod fields;
pub mod rpc;
#[cfg(test)]
mod tests;
pub mod vpn;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

pub use crate::polkit::Secret;
use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "secrets";

/// How long the shell has to say it shows a request.
pub const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// `GetSecrets` flags (NetworkManager's `NMSecretAgentGetSecretsFlags`).
pub const ALLOW_INTERACTION: u32 = 0x1;
/// The secrets NetworkManager has were wrong: ask again.
pub const REQUEST_NEW: u32 = 0x2;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The agent's registration, the part's `agent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// `secrets.enable` is off.
    Off,
    Starting,
    /// Registered with NetworkManager.
    Registered,
    /// No system bus, no NetworkManager, or registering failed otherwise.
    Unavailable,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::Registered => "registered",
            Self::Unavailable => "unavailable",
        }
    }
}

/// What the agent reads from the connection NetworkManager asks about.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Connection {
    /// `connection.id`: its name.
    pub id: String,
    pub uuid: String,
    /// `connection.type`: `802-11-wireless`, `vpn`, `wireguard`, ...
    pub kind: String,
    /// The Wi-Fi network's name, or "".
    pub ssid: String,
    /// `802-11-wireless-security.key-mgmt` and `.auth-alg`.
    pub key_mgmt: String,
    pub auth_alg: String,
    /// `802-11-wireless-security.wep-tx-keyidx`.
    pub wep_index: u32,
    /// `802-1x.eap`.
    pub eap: Vec<String>,
    /// `vpn.service-type`.
    pub vpn_service: String,
    /// `vpn.data`, for the plugin's auth dialog.
    pub vpn_data: BTreeMap<String, String>,
    /// `vpn.secrets` NetworkManager already has, for the auth dialog, so
    /// it does not ask for them again. Never logged (see Debug); like the
    /// D-Bus message they came in, not wiped.
    pub vpn_secrets: BTreeMap<String, String>,
}

impl std::fmt::Debug for Connection {
    // Never the secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("id", &self.id)
            .field("uuid", &self.uuid)
            .field("kind", &self.kind)
            .field("ssid", &self.ssid)
            .field("key_mgmt", &self.key_mgmt)
            .field("vpn_service", &self.vpn_service)
            .field("vpn_secrets", &self.vpn_secrets.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// One `GetSecrets` call.
#[derive(Debug, Clone)]
pub struct Request {
    pub connection: Connection,
    /// The settings object's path, for `CancelGetSecrets`.
    pub path: String,
    /// The setting the secrets are for: `802-11-wireless-security`,
    /// `802-1x`, `vpn`, ...
    pub setting: String,
    pub hints: Vec<String>,
    pub flags: u32,
}

/// One thing to ask for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    /// The secret's key in the setting (`psk`, `password`, ...).
    pub key: String,
    pub label: String,
    /// Hide what is typed.
    pub secret: bool,
}

/// What a request asks for, worked out from the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// "wifi", "8021x", "vpn" or "other".
    pub kind: &'static str,
    pub fields: Vec<Field>,
    /// The plugin's or NetworkManager's words about it, or "".
    pub message: String,
}

/// How a request ended, for NetworkManager.
pub enum Outcome {
    /// The values for `setting`, one per field. A VPN plugin's go in the
    /// setting's `secrets` dictionary (`vpn` true).
    Secrets {
        setting: String,
        values: Vec<(String, Secret)>,
        vpn: bool,
    },
    /// The user dismissed it, or NetworkManager withdrew it.
    Cancelled,
    /// Nothing to give, and why.
    NoSecrets(String),
}

impl std::fmt::Debug for Outcome {
    // Never the values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Secrets {
                setting, values, ..
            } => f
                .debug_struct("Secrets")
                .field("setting", setting)
                .field("keys", &values.iter().map(|(k, _)| k).collect::<Vec<_>>())
                .finish(),
            Self::Cancelled => f.write_str("Cancelled"),
            Self::NoSecrets(why) => f.debug_tuple("NoSecrets").field(why).finish(),
        }
    }
}

/// Where a VPN plugin's fields come from (its auth dialog in the daemon,
/// a fake in tests). None: the plugin has no dialog strata can ask.
pub trait Dialogs: Send + Sync {
    /// `hints` are NetworkManager's (a challenge, a message), passed on
    /// to the dialog.
    fn fields<'a>(
        &'a self,
        connection: &'a Connection,
        hints: &'a [String],
        retry: bool,
    ) -> BoxFuture<'a, Option<Plan>>;
}

/// One request in the part. Never anything typed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    id: u64,
    kind: &'static str,
    /// The connection's name.
    connection: String,
    uuid: String,
    /// The Wi-Fi network's name, or "".
    ssid: String,
    setting: String,
    fields: Vec<Field>,
    message: String,
    /// NetworkManager asks again: the last answer was wrong.
    retry: bool,
    /// Unix milliseconds.
    since: u64,
}

/// What the shell sends a request.
enum Event {
    Respond(HashMap<String, Secret>),
    Cancel,
}

struct Pending {
    view: View,
    path: String,
    shown: Option<oneshot::Sender<()>>,
    events: mpsc::UnboundedSender<Event>,
}

struct Inner {
    next: u64,
    pending: BTreeMap<u64, Pending>,
    status: Status,
}

pub struct Agent {
    hub: Arc<StateHub>,
    dialogs: Arc<dyn Dialogs>,
    inner: Mutex<Inner>,
}

/// Takes the request out of the part however `get_secrets` ends.
struct Guard<'a> {
    agent: &'a Agent,
    id: u64,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let mut inner = self.agent.lock();
        if inner.pending.remove(&self.id).is_some() {
            self.agent.publish(&inner);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl Agent {
    pub fn new(hub: Arc<StateHub>, dialogs: Arc<dyn Dialogs>, status: Status) -> Arc<Self> {
        let agent = Arc::new(Self {
            hub,
            dialogs,
            inner: Mutex::new(Inner {
                next: 0,
                pending: BTreeMap::new(),
                status,
            }),
        });
        agent.publish(&agent.lock());
        agent
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        let requests: Vec<&View> = inner.pending.values().map(|p| &p.view).collect();
        self.hub.set(
            PART,
            json!({
                "agent": inner.status.as_str(),
                "requests": requests,
            }),
        );
    }

    pub fn set_status(&self, status: Status) {
        let mut inner = self.lock();
        inner.status = status;
        self.publish(&inner);
    }

    /// What to ask for: from the settings, or a VPN plugin's dialog.
    async fn plan(&self, request: &Request) -> Result<Plan, String> {
        let retry = request.flags & REQUEST_NEW != 0;
        if request.setting == "vpn" && request.connection.kind == "vpn" {
            let mut plan = match self
                .dialogs
                .fields(&request.connection, &request.hints, retry)
                .await
            {
                Some(plan) => plan,
                None => fields::vpn_fallback(),
            };
            if plan.message.is_empty() {
                plan.message = fields::hint_message(&request.hints);
            }
            return Ok(plan);
        }
        fields::plan(request)
    }

    /// Runs one `GetSecrets` call to its end (see the module docs).
    /// Dropping the future takes the request down.
    pub async fn get_secrets(&self, request: Request) -> Outcome {
        if request.flags & ALLOW_INTERACTION == 0 {
            return Outcome::NoSecrets("strata keeps no secrets and may not ask".into());
        }
        let vpn = request.setting == "vpn" && request.connection.kind == "vpn";
        let plan = match self.plan(&request).await {
            Ok(plan) if !plan.fields.is_empty() => plan,
            // The plugin's dialog has nothing to ask (every secret saved,
            // or none needed): NetworkManager goes on with what it has.
            Ok(_) if vpn => {
                return Outcome::Secrets {
                    setting: request.setting.clone(),
                    values: Vec::new(),
                    vpn: true,
                }
            }
            Ok(_) => return Outcome::NoSecrets("nothing to ask for".into()),
            Err(why) => return Outcome::NoSecrets(why),
        };
        let (shown_tx, shown_rx) = oneshot::channel();
        let (events_tx, mut events) = mpsc::unbounded_channel();
        let id = {
            let mut inner = self.lock();
            inner.next += 1;
            let id = inner.next;
            let view = View {
                id,
                kind: plan.kind,
                connection: request.connection.id.clone(),
                uuid: request.connection.uuid.clone(),
                ssid: request.connection.ssid.clone(),
                setting: request.setting.clone(),
                fields: plan.fields.clone(),
                message: plan.message.clone(),
                retry: request.flags & REQUEST_NEW != 0,
                since: now_ms(),
            };
            inner.pending.insert(
                id,
                Pending {
                    view,
                    path: request.path.clone(),
                    shown: Some(shown_tx),
                    events: events_tx,
                },
            );
            self.publish(&inner);
            id
        };
        let _guard = Guard { agent: self, id };
        tracing::info!(
            "secrets: {} for {:?} requested (request {id})",
            request.setting,
            request.connection.id
        );
        let outcome = self.run(id, &request, &plan, shown_rx, &mut events).await;
        match &outcome {
            Outcome::Secrets { .. } => tracing::info!("secrets: request {id} answered"),
            Outcome::Cancelled => tracing::info!("secrets: request {id} cancelled"),
            Outcome::NoSecrets(why) => tracing::info!("secrets: request {id} failed: {why}"),
        }
        outcome
    }

    async fn run(
        &self,
        id: u64,
        request: &Request,
        plan: &Plan,
        shown_rx: oneshot::Receiver<()>,
        events: &mut mpsc::UnboundedReceiver<Event>,
    ) -> Outcome {
        // An answer that comes before `shown` counts as shown.
        let early = tokio::select! {
            shown = tokio::time::timeout(SHOWN_TIMEOUT, shown_rx) => {
                if !matches!(shown, Ok(Ok(()))) {
                    tracing::warn!("secrets: no shell showed request {id}; failing it");
                    return Outcome::NoSecrets("no shell showed the prompt".into());
                }
                None
            }
            event = events.recv() => Some(event),
        };
        let mut next = early;
        loop {
            let event = match next.take() {
                Some(event) => event,
                None => events.recv().await,
            };
            match event {
                Some(Event::Respond(mut values)) => {
                    // Every field, or the answer is dropped.
                    if !plan.fields.iter().all(|f| values.contains_key(&f.key)) {
                        continue;
                    }
                    let values = plan
                        .fields
                        .iter()
                        .filter_map(|f| values.remove(&f.key).map(|v| (f.key.clone(), v)))
                        .collect();
                    return Outcome::Secrets {
                        setting: request.setting.clone(),
                        values,
                        vpn: request.setting == "vpn" && request.connection.kind == "vpn",
                    };
                }
                Some(Event::Cancel) | None => return Outcome::Cancelled,
            }
        }
    }

    fn send(&self, id: u64, event: Event) -> bool {
        let inner = self.lock();
        inner
            .pending
            .get(&id)
            .is_some_and(|p| p.events.send(event).is_ok())
    }

    /// The shell shows request `id`. False when it is gone.
    pub fn shown(&self, id: u64) -> bool {
        let mut inner = self.lock();
        let Some(p) = inner.pending.get_mut(&id) else {
            return false;
        };
        if let Some(tx) = p.shown.take() {
            let _ = tx.send(());
        }
        true
    }

    /// What the user typed, by field key. False when the request is gone.
    pub fn respond(&self, id: u64, values: HashMap<String, Secret>) -> bool {
        self.send(id, Event::Respond(values))
    }

    /// The user dismissed request `id`.
    pub fn cancel(&self, id: u64) -> bool {
        self.send(id, Event::Cancel)
    }

    /// NetworkManager withdrew the request for `setting` of the connection
    /// at `path`.
    pub fn cancel_for(&self, path: &str, setting: &str) -> bool {
        let inner = self.lock();
        let mut any = false;
        for p in inner
            .pending
            .values()
            .filter(|p| p.path == path && p.view.setting == setting)
        {
            any |= p.events.send(Event::Cancel).is_ok();
        }
        any
    }

    /// NetworkManager went away: every request ends.
    pub fn cancel_all(&self) -> usize {
        let inner = self.lock();
        inner
            .pending
            .values()
            .filter(|p| p.events.send(Event::Cancel).is_ok())
            .count()
    }
}

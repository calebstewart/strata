//! GeoClue on the system bus: strata-core's agent, the Manager's `InUse`,
//! its clients' desktop ids, and the one fix night light and the weather
//! may ask for. The `location` table on the session bus's permission store
//! names the portal's apps.
//!
//! GeoClue 2.8.2's interfaces (`org.freedesktop.GeoClue2.*.xml`). Its bus
//! policy lets anyone send to it, and only it (or root) send to an agent.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::Connection;

use super::{Located, Location, AGENT_ID, CITY, CLIENT_ID, EXACT, RELOCATE, RETRY, TABLE};
use crate::portal::access::{Dialog, KIND};
use crate::portal::dialog::{Ask, Dialogs};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// GeoClue's bus name.
pub const GEOCLUE: &str = "org.freedesktop.GeoClue2";
/// Where GeoClue calls its agents.
pub const AGENT_PATH: &str = "/org/freedesktop/GeoClue2/Agent";
/// Under which GeoClue's client objects are.
pub const CLIENTS: &str = "/org/freedesktop/GeoClue2/Client";
/// How often the clients are read while the location is in use.
pub const NAMES_EVERY: Duration = Duration::from_secs(5);
/// How long a fix may take.
pub const FIX_TIMEOUT: Duration = Duration::from_secs(60);

#[zbus::proxy(
    interface = "org.freedesktop.GeoClue2.Manager",
    default_service = "org.freedesktop.GeoClue2",
    default_path = "/org/freedesktop/GeoClue2/Manager"
)]
pub trait Manager {
    fn create_client(&self) -> zbus::Result<OwnedObjectPath>;

    fn delete_client(&self, client: &ObjectPath<'_>) -> zbus::Result<()>;

    fn add_agent(&self, id: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn in_use(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.freedesktop.GeoClue2.Client",
    default_service = "org.freedesktop.GeoClue2"
)]
pub trait Client {
    fn start(&self) -> zbus::Result<()>;

    fn stop(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn desktop_id(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn set_desktop_id(&self, id: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn requested_accuracy_level(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn set_requested_accuracy_level(&self, level: u32) -> zbus::Result<()>;

    #[zbus(property)]
    fn active(&self) -> zbus::Result<bool>;

    #[zbus(signal)]
    fn location_updated(&self, old: OwnedObjectPath, new: OwnedObjectPath) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.GeoClue2.Location",
    default_service = "org.freedesktop.GeoClue2"
)]
pub trait Fix {
    #[zbus(property)]
    fn latitude(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    fn longitude(&self) -> zbus::Result<f64>;
}

/// The agent GeoClue asks.
pub struct Agent {
    pub location: Arc<Location>,
    /// The Access card, for a Flatpak that asks GeoClue itself; `None`
    /// refuses them.
    pub dialogs: Option<Arc<Dialogs>>,
}

/// What the card says to a Flatpak that asked GeoClue itself.
pub fn dialog() -> Dialog {
    let mut options = HashMap::new();
    if let Ok(icon) = OwnedValue::try_from(zbus::zvariant::Value::from("find-location-symbolic")) {
        options.insert("icon".to_owned(), icon);
    }
    Dialog::new(
        "Allow access to your location?".into(),
        "It asks for it directly, not through the portal.".into(),
        "Asked again each time: this answer is not remembered.".into(),
        &options,
    )
}

impl Agent {
    /// `AuthorizeApp`: off refuses; else the card asks.
    pub async fn authorize(&self, desktop_id: String, level: u32) -> (bool, u32) {
        if !self.location.enabled() {
            return (false, 0);
        }
        let Some(dialogs) = &self.dialogs else {
            return (false, 0);
        };
        let ask = Ask {
            kind: KIND.into(),
            app_id: desktop_id.clone(),
            parent: String::new(),
            body: dialog().view(),
        };
        let answer = dialogs.ask(ask).await;
        let allowed = answer.response == 0;
        tracing::info!(
            "location: {desktop_id} asked GeoClue directly: {}",
            if allowed { "allowed" } else { "refused" }
        );
        if allowed {
            (true, level.min(EXACT))
        } else {
            (false, 0)
        }
    }
}

#[zbus::interface(name = "org.freedesktop.GeoClue2.Agent")]
impl Agent {
    async fn authorize_app(&self, desktop_id: String, req_accuracy_level: u32) -> (bool, u32) {
        self.authorize(desktop_id, req_accuracy_level).await
    }

    #[zbus(property)]
    fn max_accuracy_level(&self) -> u32 {
        self.location.max_accuracy()
    }
}

/// The child nodes an introspection lists (its `<node name="…">`, the
/// object's own left out).
pub fn child_nodes(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<node") {
        rest = &rest[at + 5..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        let name = tag
            .split_once("name=\"")
            .and_then(|(_, n)| n.split_once('"'))
            .map(|(n, _)| n);
        if let Some(name) = name.filter(|n| !n.is_empty() && !n.starts_with('/')) {
            out.push(name.to_owned());
        }
    }
    out
}

/// The desktop ids of GeoClue's active clients. GeoClue may not answer a
/// process that is not the client's own: then none, and the location's use
/// goes unnamed.
pub async fn active_clients(system: &Connection) -> Vec<String> {
    let xml = match zbus::fdo::IntrospectableProxy::builder(system)
        .destination(GEOCLUE)
        .and_then(|b| b.path(CLIENTS))
    {
        Ok(b) => match b.build().await {
            Ok(proxy) => proxy.introspect().await.unwrap_or_default(),
            Err(_) => return Vec::new(),
        },
        Err(_) => return Vec::new(),
    };
    let mut ids = Vec::new();
    for node in child_nodes(&xml) {
        let path = format!("{CLIENTS}/{node}");
        let proxy = match ClientProxy::builder(system)
            .path(path.as_str())
            .map(|b| b.cache_properties(CacheProperties::No))
        {
            Ok(b) => b.build().await,
            Err(err) => Err(err),
        };
        let Ok(proxy) = proxy else {
            continue;
        };
        match (proxy.active().await, proxy.desktop_id().await) {
            (Ok(true), Ok(id)) => ids.push(id),
            (Ok(false), _) => {}
            (Err(err), _) | (_, Err(err)) => {
                tracing::debug!("location: cannot read GeoClue's client {path}: {err}")
            }
        }
    }
    ids
}

/// One fix at city accuracy, as client [`CLIENT_ID`], then stops.
pub async fn locate(system: &Connection) -> Result<(f64, f64), String> {
    let manager = ManagerProxy::new(system).await.map_err(|e| e.to_string())?;
    let path = manager.create_client().await.map_err(|e| e.to_string())?;
    let client = ClientProxy::builder(system)
        .path(path.clone())
        .map_err(|e| e.to_string())?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let fix = async {
        client.set_desktop_id(CLIENT_ID).await?;
        client.set_requested_accuracy_level(CITY).await?;
        let mut updates = client.receive_location_updated().await?;
        client.start().await?;
        let Ok(Some(update)) = tokio::time::timeout(FIX_TIMEOUT, updates.next()).await else {
            return Err(zbus::Error::Failure("no fix in time".into()));
        };
        let new = update.args()?.new().clone();
        let fix = FixProxy::builder(system)
            .path(new)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok::<_, zbus::Error>((fix.latitude().await?, fix.longitude().await?))
    }
    .await;
    let _ = client.stop().await;
    let _ = manager.delete_client(&path.as_ref()).await;
    fix.map_err(|e| e.to_string())
}

/// Asks for a fix every [`RELOCATE`], or [`RETRY`] after a failure, and
/// tells `located`.
async fn relocate(system: Connection, located: Vec<Located>) {
    loop {
        match locate(&system).await {
            Ok((latitude, longitude)) => {
                tracing::info!("location: GeoClue gave night light and the weather a place");
                for tell in &located {
                    tell(latitude, longitude);
                }
                tokio::time::sleep(RELOCATE).await;
            }
            Err(err) => {
                tracing::info!("location: no place from GeoClue ({err})");
                tokio::time::sleep(RETRY).await;
            }
        }
    }
}

/// Follows the Manager's `InUse`, and while it is true, its clients.
async fn follow_in_use(location: Arc<Location>, system: Connection) {
    let manager = match ManagerProxy::new(&system).await {
        Ok(m) => m,
        Err(err) => {
            tracing::warn!("location: cannot follow GeoClue ({err})");
            return;
        }
    };
    let mut changes = manager.receive_in_use_changed().await;
    let mut in_use = manager.in_use().await.unwrap_or(false);
    loop {
        location.set_in_use(in_use, tokio::time::Instant::now());
        if in_use {
            location.set_hosts(active_clients(&system).await);
        }
        tokio::select! {
            change = changes.next() => match change {
                Some(c) => in_use = c.get().await.unwrap_or(false),
                None => return,
            },
            _ = tokio::time::sleep(NAMES_EVERY), if in_use => {}
        }
    }
}

/// Whether the bus can start GeoClue.
async fn activatable(system: &Connection) -> bool {
    match zbus::fdo::DBusProxy::new(system).await {
        Ok(proxy) => proxy
            .list_activatable_names()
            .await
            .is_ok_and(|names| names.iter().any(|n| n.as_str() == GEOCLUE)),
        Err(_) => false,
    }
}

/// Serves the agent on `system` and registers it with GeoClue, again
/// whenever GeoClue starts. With `located`, night light and the weather
/// are told a place once the agent is registered. Runs for the daemon's
/// lifetime.
pub async fn run(
    location: Arc<Location>,
    dialogs: Option<Arc<Dialogs>>,
    system: Connection,
    located: Vec<Located>,
) {
    let agent = Agent {
        location: location.clone(),
        dialogs,
    };
    if let Err(err) = system.object_server().at(AGENT_PATH, agent).await {
        tracing::warn!("location: cannot serve GeoClue's agent ({err})");
        location.set_status(false, Some(err.to_string()));
        return;
    }
    // The switch is the agent's MaxAccuracyLevel: GeoClue follows it.
    {
        let system = system.clone();
        let mut switch = location.watch();
        tokio::spawn(async move {
            while switch.changed().await.is_ok() {
                let Ok(iface) = system
                    .object_server()
                    .interface::<_, Agent>(AGENT_PATH)
                    .await
                else {
                    return;
                };
                let agent = iface.get().await;
                if let Err(err) = agent
                    .max_accuracy_level_changed(iface.signal_emitter())
                    .await
                {
                    tracing::warn!("location: cannot tell GeoClue the switch ({err})");
                }
            }
        });
    }
    let owners = match zbus::fdo::DBusProxy::new(&system).await {
        Ok(proxy) => proxy
            .receive_name_owner_changed_with_args(&[(0, GEOCLUE)])
            .await
            .ok(),
        Err(_) => None,
    };
    let mut following: Option<tokio::task::JoinHandle<()>> = None;
    let mut relocating = false;
    let mut attempt = async |following: &mut Option<tokio::task::JoinHandle<()>>| {
        if register(&location, &system, following).await && !located.is_empty() && !relocating {
            relocating = true;
            tokio::spawn(relocate(system.clone(), located.clone()));
        }
    };
    attempt(&mut following).await;
    let Some(mut owners) = owners else {
        tracing::warn!("location: cannot follow GeoClue; a restart of it will not be noticed");
        std::future::pending::<()>().await;
        return;
    };
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else {
            continue;
        };
        if args.new_owner().is_some() {
            tracing::info!("location: GeoClue started; registering again");
            attempt(&mut following).await;
        } else {
            // GeoClue stops when idle, and the bus starts it again for the
            // next app: then the agent registers again.
            if let Some(f) = following.take() {
                f.abort();
            }
            location.set_in_use(false, tokio::time::Instant::now());
            if !activatable(&system).await {
                location.set_missing();
            }
        }
    }
    tracing::warn!("location: lost the system bus");
    location.set_status(false, Some("lost the system bus".into()));
}

/// Registers the agent; on success follows `InUse` in `following` (the
/// last such task stopped).
async fn register(
    location: &Arc<Location>,
    system: &Connection,
    following: &mut Option<tokio::task::JoinHandle<()>>,
) -> bool {
    let result = match ManagerProxy::new(system).await {
        Ok(manager) => manager.add_agent(AGENT_ID).await,
        Err(err) => Err(err),
    };
    match result {
        Ok(()) => {
            tracing::info!("location: registered as GeoClue's agent");
            location.set_status(true, None);
            if let Some(f) = following.take() {
                f.abort();
            }
            *following = Some(tokio::spawn(follow_in_use(
                location.clone(),
                system.clone(),
            )));
            true
        }
        Err(err) if unknown(&err) => {
            tracing::info!("location: no GeoClue on the system bus");
            location.set_missing();
            false
        }
        Err(err) => {
            tracing::info!("location: GeoClue refused the agent ({err})");
            location.set_status(false, Some(refused(&err)));
            false
        }
    }
}

/// The bus has no such service to start.
fn unknown(err: &zbus::Error) -> bool {
    matches!(err, zbus::Error::MethodError(name, _, _)
        if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown")
}

/// Why GeoClue refused, for people.
fn refused(err: &zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(_, Some(text), _) => text.clone(),
        other => other.to_string(),
    }
}

/// Follows the permission store's `location` table on `session`.
pub async fn follow_store(location: Arc<Location>, session: Connection) {
    let proxy = match PermissionStoreProxy::new(&session).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("location: no permission store ({err})");
            return;
        }
    };
    // Subscribed before the first read, so a start in between is seen.
    let mut stream = match proxy
        .receive_changed_with_args(&[(0, TABLE), (1, TABLE)])
        .await
    {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("location: cannot follow the permission store ({err})");
            return;
        }
    };
    let seed = proxy
        .lookup(TABLE, TABLE)
        .await
        .map(|(apps, _)| apps)
        .unwrap_or_default();
    location.seed(&seed);
    while let Some(signal) = stream.next().await {
        let Ok(args) = signal.args() else {
            continue;
        };
        if *args.table() != TABLE || *args.id() != TABLE {
            continue;
        }
        let now = tokio::time::Instant::now();
        if *args.deleted() {
            location.stamps(&HashMap::new(), now);
        } else {
            location.stamps(args.permissions(), now);
        }
    }
}

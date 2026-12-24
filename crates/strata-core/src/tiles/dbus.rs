//! `art.calebstew.Strata.Tiles1` on the session bus (see [`super`]), the
//! signals it sends, and the permission store's [`TABLE`].

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{
    verify, ActionValue, Approval, BoxFuture, Grants, Refused, ServerStatus, Signals, Tiles, Val,
    INTERFACE, MESSAGE_MAX, NAME, PATH, TABLE, VERSION,
};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// A refused call, as the app sees it.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "art.calebstew.Strata.Tiles1.Error")]
pub enum TileError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownApp(String),
    InvalidTile(String),
    TooMany(String),
    InUse(String),
    NoSuchTile(String),
}

impl From<Refused> for TileError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::InvalidTile(m) => Self::InvalidTile(m),
            Refused::TooMany(m) => Self::TooMany(m),
            Refused::InUse(m) => Self::InUse(m),
            Refused::NoSuchTile(m) => Self::NoSuchTile(m),
        }
    }
}

/// What strata-core knows of a caller from its pid: the Flatpak it runs
/// in, and the app id of its systemd unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    pub flatpak: Option<String>,
    pub unit: Option<String>,
}

pub type CallerOf = Arc<dyn Fn(u32) -> Caller + Send + Sync>;

/// The daemon's [`CallerOf`]: `.flatpak-info`, then `/proc/<pid>/cgroup`.
pub fn proc_caller_of(sandbox: Arc<dyn crate::portal::background::Sandbox>) -> CallerOf {
    Arc::new(move |pid| Caller {
        flatpak: sandbox.app_of(i64::from(pid)),
        unit: std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
            .ok()
            .and_then(|c| crate::tray::scope_app_id(&c)),
    })
}

/// A variant from the app, as [`Val`]. Arrays of dictionaries are menu
/// rows; nested deeper than that is [`Val::Other`].
fn val(v: &Value<'_>, depth: u8) -> Val {
    match v {
        Value::Value(inner) => val(inner, depth),
        Value::Str(s) => Val::Str(s.to_string()),
        Value::Bool(b) => Val::Bool(*b),
        Value::F64(n) => Val::Num(*n),
        Value::I32(n) => Val::Num(f64::from(*n)),
        Value::U32(n) => Val::Num(f64::from(*n)),
        Value::I16(n) => Val::Num(f64::from(*n)),
        Value::U16(n) => Val::Num(f64::from(*n)),
        Value::U8(n) => Val::Num(f64::from(*n)),
        #[allow(clippy::cast_precision_loss)]
        Value::I64(n) => Val::Num(*n as f64),
        #[allow(clippy::cast_precision_loss)]
        Value::U64(n) => Val::Num(*n as f64),
        Value::Array(a) if depth == 0 => {
            let mut rows = Vec::new();
            for e in a.iter() {
                match dict(e, depth + 1) {
                    Some(d) => rows.push(d),
                    None => return Val::Other,
                }
            }
            Val::Dicts(rows)
        }
        _ => Val::Other,
    }
}

fn dict(v: &Value<'_>, depth: u8) -> Option<BTreeMap<String, Val>> {
    match v {
        Value::Value(inner) => dict(inner, depth),
        Value::Dict(d) => {
            let mut out = BTreeMap::new();
            for (k, v) in d.iter() {
                let Value::Str(k) = k else { return None };
                out.insert(k.to_string(), val(v, depth));
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn vals(map: &HashMap<String, OwnedValue>) -> BTreeMap<String, Val> {
    map.iter().map(|(k, v)| (k.clone(), val(v, 0))).collect()
}

fn sender(header: &Header<'_>) -> Result<String, TileError> {
    header
        .sender()
        .map(|s| s.to_string())
        .ok_or_else(|| TileError::ZBus(zbus::Error::Failure("no sender".into())))
}

/// Refuses a dictionary over [`MESSAGE_MAX`] once serialised.
fn too_big(map: &HashMap<String, OwnedValue>) -> Result<(), TileError> {
    let ctxt = zbus::zvariant::serialized::Context::new_dbus(zbus::zvariant::LE, 0);
    let size = zbus::zvariant::to_bytes(ctxt, map).map_or(usize::MAX, |d| d.len());
    if size > MESSAGE_MAX {
        Err(TileError::InvalidTile(format!(
            "a tile's message is at most {MESSAGE_MAX} bytes"
        )))
    } else {
        Ok(())
    }
}

pub struct Service {
    tiles: Arc<Tiles>,
    caller_of: CallerOf,
}

#[zbus::interface(name = "art.calebstew.Strata.Tiles1")]
impl Service {
    #[zbus(property)]
    async fn version(&self) -> u32 {
        VERSION
    }

    /// Adds a tile, or takes over one's own after a restart. Returns
    /// "approved", "pending" or "denied".
    async fn register(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        tile_id: String,
        tile: HashMap<String, OwnedValue>,
    ) -> Result<String, TileError> {
        too_big(&tile)?;
        let sender = sender(&header)?;
        let dbus = zbus::fdo::DBusProxy::new(connection).await?;
        let sender_name = BusName::try_from(sender.as_str())
            .map_err(|e| TileError::ZBus(zbus::Error::Names(e)))?;
        let owns_claim = match BusName::try_from(app_id.as_str()) {
            Ok(BusName::WellKnown(n)) => dbus
                .get_name_owner(BusName::WellKnown(n))
                .await
                .is_ok_and(|o| o.as_str() == sender),
            _ => false,
        };
        let pid = dbus
            .get_connection_unix_process_id(sender_name.clone())
            .await
            .unwrap_or(0);
        let caller_of = self.caller_of.clone();
        let caller = tokio::task::spawn_blocking(move || {
            if pid > 0 {
                caller_of(pid)
            } else {
                Caller::default()
            }
        })
        .await
        .unwrap_or_default();
        verify(
            &app_id,
            caller.flatpak.as_deref(),
            owns_claim,
            caller.unit.as_deref(),
        )
        .map_err(|m| {
            tracing::warn!("tiles: refused {app_id}/{tile_id} from {sender}: {m}");
            TileError::UnknownApp(m)
        })?;
        let approval = self
            .tiles
            .register(&sender, &app_id, &tile_id, &vals(&tile))
            .await
            .inspect_err(|r| {
                tracing::warn!("tiles: refused {app_id}/{tile_id} from {sender}: {r:?}")
            })?;
        // The sender may have left while it was looked up, before there was
        // a tile for its leaving to end.
        if !dbus.name_has_owner(sender_name).await.unwrap_or(true) {
            self.tiles.owner_gone(&sender);
        }
        Ok(approval.as_str().to_owned())
    }

    /// Changes some of a tile's keys; the rest keep their values.
    async fn update(
        &self,
        #[zbus(header)] header: Header<'_>,
        tile_id: String,
        changes: HashMap<String, OwnedValue>,
    ) -> Result<(), TileError> {
        too_big(&changes)?;
        let sender = sender(&header)?;
        Ok(self.tiles.update(&sender, &tile_id, &vals(&changes))?)
    }

    async fn remove(
        &self,
        #[zbus(header)] header: Header<'_>,
        tile_id: String,
    ) -> Result<(), TileError> {
        let sender = sender(&header)?;
        Ok(self.tiles.remove(&sender, &tile_id)?)
    }

    /// Sent to the tile's owner only.
    #[zbus(signal)]
    async fn action(
        emitter: &SignalEmitter<'_>,
        tile_id: &str,
        action: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;

    /// Sent to the tile's owner only.
    #[zbus(signal)]
    async fn approval(
        emitter: &SignalEmitter<'_>,
        tile_id: &str,
        approval: &str,
    ) -> zbus::Result<()>;
}

/// Unicast signals on the service's connection.
struct Bus(Connection);

impl Bus {
    async fn emit(
        &self,
        owner: &str,
        member: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType + Sync),
    ) {
        if let Err(err) = self
            .0
            .emit_signal(Some(owner), PATH, INTERFACE, member, body)
            .await
        {
            tracing::debug!("tiles: cannot send {member} to {owner} ({err})");
        }
    }
}

impl Signals for Bus {
    fn action<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        action: &'a str,
        value: ActionValue,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let v = match value {
                ActionValue::Bool(b) => Value::from(b),
                ActionValue::Str(s) => Value::from(s),
                ActionValue::Num(n) => Value::from(n),
            };
            self.emit(owner, "Action", &(tile, action, v)).await;
        })
    }

    fn approval<'a>(
        &'a self,
        owner: &'a str,
        tile: &'a str,
        approval: Approval,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Approval", &(tile, approval.as_str()))
                .await;
        })
    }
}

/// [`TABLE`] in the permission store.
struct Store(PermissionStoreProxy<'static>);

impl Grants for Store {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            match self.0.lookup(TABLE, key).await {
                Ok((mut apps, _)) => Ok(apps.remove(app)),
                // No such table or id yet: no answer.
                Err(zbus::Error::MethodError(name, _, _))
                    if name.as_str() == "org.freedesktop.portal.Error.NotFound" =>
                {
                    Ok(None)
                }
                Err(err) => Err(err),
            }
        })
    }

    fn answer<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
        allow: bool,
        label: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move {
            let value = if allow { "yes" } else { "no" };
            self.0
                .set_permission(TABLE, true, key, app, &[value])
                .await?;
            let mut data = HashMap::new();
            data.insert("label", Value::from(label));
            self.0.set_value(TABLE, true, key, &Value::from(data)).await
        })
    }
}

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    tiles: Arc<Tiles>,
    caller_of: CallerOf,
) -> Option<Connection> {
    let service = Service {
        tiles: tiles.clone(),
        caller_of,
    };
    let connection = match builder.serve_at(PATH, service).map(|b| b.build()) {
        Ok(fut) => fut.await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("tiles: no session bus ({err}); no external tiles");
            tiles.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    let store = match PermissionStoreProxy::new(&connection).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("tiles: no permission store proxy ({err})");
            tiles.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    tiles.attach(
        Arc::new(Store(store.clone())),
        Arc::new(Bus(connection.clone())),
    );
    // Before the name: no app can register until both are followed.
    tokio::spawn(follow_store(store, tiles.clone()));
    let owners = follow_owners(connection.clone(), tiles.clone()).await;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("tiles: serving {NAME}");
            tiles.set_status(ServerStatus::Owned);
            if let Some(owners) = owners {
                tokio::spawn(owners);
            }
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("tiles: another process owns {NAME}; no external tiles");
            tiles.set_status(ServerStatus::Taken);
            None
        }
        Err(err) => {
            tracing::warn!("tiles: cannot request {NAME}: {err}");
            tiles.set_status(ServerStatus::Unavailable);
            None
        }
    }
}

/// Subscribes to connections leaving the bus; the future ends their
/// tiles until strata-core stops.
async fn follow_owners(
    connection: Connection,
    tiles: Arc<Tiles>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("tiles: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                tiles.owner_gone(args.name());
            }
        }
    })
}

/// Follows the store's `Changed` for [`TABLE`]: a grant revoked or
/// forgotten in the palette takes the tile out at once.
async fn follow_store(store: PermissionStoreProxy<'static>, tiles: Arc<Tiles>) {
    let mut stream = match store.receive_changed_with_args(&[(0, TABLE)]).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("tiles: cannot follow the permission store ({err})");
            return;
        }
    };
    while let Some(signal) = stream.next().await {
        let Ok(a) = signal.args() else { continue };
        if *a.table() != TABLE {
            continue;
        }
        let apps = (!a.deleted()).then(|| a.permissions().clone());
        tiles.store_changed(a.id(), apps.as_ref()).await;
    }
}

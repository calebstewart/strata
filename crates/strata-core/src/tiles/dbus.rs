//! `art.calebstew.Strata.Tiles1` on the session bus (see [`super`]), the
//! signals it sends, and the permission store's [`TABLE`].

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{
    ActionValue, Approval, BoxFuture, Refused, ServerStatus, Signals, Tiles, INTERFACE,
    MESSAGE_MAX, NAME, PATH, TABLE, VERSION,
};
use crate::extapp::{self, vals, AppName, CallerOf, ClaimError};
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

/// Refuses a dictionary over [`MESSAGE_MAX`] once serialised.
fn too_big(map: &HashMap<String, OwnedValue>) -> Result<(), TileError> {
    if extapp::message_size(map) > MESSAGE_MAX {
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
    app_name: AppName,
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
        let sender = extapp::sender(&header)?;
        match extapp::check_claim(connection, &sender, &app_id, &self.caller_of).await {
            Ok(()) => {}
            Err(ClaimError::Bus(e)) => return Err(TileError::ZBus(e)),
            Err(ClaimError::Unknown(m)) => {
                tracing::warn!("tiles: refused {app_id}/{tile_id} from {sender}: {m}");
                return Err(TileError::UnknownApp(m));
            }
        }
        let name = {
            let app_name = self.app_name.clone();
            let id = app_id.clone();
            tokio::task::spawn_blocking(move || app_name(&id))
                .await
                .unwrap_or_else(|_| app_id.clone())
        };
        let approval = self
            .tiles
            .register(&sender, &app_id, &name, &tile_id, &vals(&tile))
            .await
            .inspect_err(|r| {
                tracing::warn!("tiles: refused {app_id}/{tile_id} from {sender}: {r:?}")
            })?;
        // The sender may have left while it was looked up, before there was
        // a tile for its leaving to end.
        if extapp::left(connection, &sender).await {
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
        let sender = extapp::sender(&header)?;
        Ok(self.tiles.update(&sender, &tile_id, &vals(&changes))?)
    }

    async fn remove(
        &self,
        #[zbus(header)] header: Header<'_>,
        tile_id: String,
    ) -> Result<(), TileError> {
        let sender = extapp::sender(&header)?;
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

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    tiles: Arc<Tiles>,
    caller_of: CallerOf,
    app_name: AppName,
) -> Option<Connection> {
    let service = Service {
        tiles: tiles.clone(),
        caller_of,
        app_name,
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
        Arc::new(extapp::Store::new(store.clone(), TABLE)),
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

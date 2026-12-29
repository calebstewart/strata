//! `art.calebstew.Strata.Permissions1` on the session bus (see [`super`]).

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{
    Asker, Batch, Item, Refused, Results, Signals, TileAsk, TileAsks, INTERFACE, NAME, PATH,
    VERSION,
};
use crate::extapp::{self, AppName, BoxFuture, CallerOf, ClaimError, Grants};
use crate::grants;
use crate::portal::callers::Callers;
use crate::portal::permissions::dbus::PermissionStoreProxy;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "art.calebstew.Strata.Permissions1.Error")]
pub enum PermissionsError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownApp(String),
    Invalid(String),
    InUse(String),
    TooMany(String),
    Unavailable(String),
}

impl From<Refused> for PermissionsError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::Invalid(m) => Self::Invalid(m),
            Refused::InUse(m) => Self::InUse(m),
            Refused::TooMany(m) => Self::TooMany(m),
            Refused::Unavailable(m) => Self::Unavailable(m),
        }
    }
}

fn owned(value: Value<'_>) -> OwnedValue {
    // Only a value holding a file descriptor can fail to convert.
    OwnedValue::try_from(value).expect("a value without fds converts")
}

/// One item as the app reads it (`a{sv}`). Keys only grow.
pub fn item_dict(item: &Item) -> HashMap<String, OwnedValue> {
    let mut d = HashMap::from([(
        "result".to_owned(),
        owned(Value::from(item.outcome.as_str())),
    )]);
    if let Some(r) = item.reason {
        d.insert("reason".to_owned(), owned(Value::from(r.as_str())));
    }
    if !item.omitted.is_empty() {
        d.insert(
            "omitted".to_owned(),
            owned(Value::from(item.omitted.clone())),
        );
    }
    d
}

pub fn results_dict(results: &Results) -> HashMap<String, HashMap<String, OwnedValue>> {
    results
        .iter()
        .map(|(k, v)| (k.clone(), item_dict(v)))
        .collect()
}

/// The tiles described in `options`' `tiles` (`a{sa{sv}}`, by tile id). One
/// not described properly is left out.
pub fn tile_asks(options: &HashMap<String, OwnedValue>) -> TileAsks {
    let Some(Value::Dict(said)) = options.get("tiles").map(|v| &**v) else {
        return TileAsks::new();
    };
    said.iter()
        .filter_map(|(id, tile)| {
            let Value::Str(id) = id else { return None };
            Some((id.to_string(), TileAsk::parse(&extapp::dict(tile, 0)?)?))
        })
        .collect()
}

type Reply = (u32, HashMap<String, HashMap<String, OwnedValue>>);

pub struct Service {
    batch: Arc<Batch>,
    caller_of: CallerOf,
    app_name: AppName,
    callers: Arc<Callers>,
}

#[zbus::interface(name = "art.calebstew.Strata.Permissions1")]
impl Service {
    #[zbus(property)]
    async fn version(&self) -> u32 {
        VERSION
    }

    /// The permission ids this strata can ask for ahead.
    async fn known(&self) -> Vec<String> {
        super::known()
    }

    /// Asks for `items` for the caller's own `app_id`, on one card. The
    /// tiles among them are described in `options` ([`tile_asks`]).
    async fn request(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        items: Vec<String>,
        options: HashMap<String, OwnedValue>,
    ) -> Result<Reply, PermissionsError> {
        if extapp::message_size(&options) > 4096 {
            return Err(PermissionsError::Invalid(
                "the options are at most 4096 bytes".into(),
            ));
        }
        super::check_items(&items)?;
        let sender = extapp::sender(&header)?;
        let (caller, _) =
            match extapp::claim_caller(connection, &sender, &app_id, &self.caller_of).await {
                Ok(c) => c,
                Err(ClaimError::Bus(e)) => return Err(PermissionsError::ZBus(e)),
                Err(ClaimError::Unknown(m)) => {
                    tracing::warn!("permissions1: refused {app_id} from {sender}: {m}");
                    return Err(PermissionsError::UnknownApp(m));
                }
            };
        let learned = self.callers.id_of(connection, &sender).await;
        let sandboxed = caller.flatpak.is_some();
        let all_devices = caller.all_devices;
        let (name, portal) = {
            let app_name = self.app_name.clone();
            let id = app_id.clone();
            tokio::task::spawn_blocking(move || {
                (
                    app_name(&id),
                    caller.portal_knows(&id, learned.as_deref(), crate::desktop::glib_finds),
                )
            })
            .await
            .unwrap_or_else(|_| (app_id.clone(), false))
        };
        let asker = Asker {
            owner: sender.clone(),
            app: app_id.clone(),
            name,
            sandboxed,
            portal,
            all_devices,
        };
        let (request, results) = self
            .batch
            .request(&asker, &items, &tile_asks(&options))
            .await
            .inspect_err(|r| tracing::warn!("permissions1: refused {app_id}: {r:?}"))?;
        // The sender may have left while it was looked up.
        if extapp::left(connection, &sender).await {
            self.batch.owner_gone(&sender);
        }
        Ok((request, results_dict(&results)))
    }
}

/// Sends the signal, to one connection.
pub struct Bus(pub Connection);

impl Signals for Bus {
    fn answered<'a>(
        &'a self,
        owner: &'a str,
        request: u32,
        results: &'a Results,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Err(err) = self
                .0
                .emit_signal(
                    Some(owner),
                    PATH,
                    INTERFACE,
                    "Answered",
                    &(request, results_dict(results)),
                )
                .await
            {
                tracing::debug!("permissions1: cannot send Answered to {owner} ({err})");
            }
        })
    }
}

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    batch: Arc<Batch>,
    caller_of: CallerOf,
    app_name: AppName,
    callers: Arc<Callers>,
) -> Option<Connection> {
    let service = Service {
        batch: batch.clone(),
        caller_of,
        app_name,
        callers,
    };
    let connection = match builder.serve_at(PATH, service).map(|b| b.build()) {
        Ok(fut) => fut.await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("permissions1: no session bus ({err}); no Permissions1");
            return None;
        }
    };
    let store = match PermissionStoreProxy::new(&connection).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("permissions1: no permission store proxy ({err})");
            return None;
        }
    };
    let tables: HashMap<&'static str, Arc<dyn Grants>> = grants::ALL
        .iter()
        .map(|p| {
            let g: Arc<dyn Grants> = Arc::new(if p.portal {
                extapp::Store::portal(store.clone(), p.table)
            } else {
                extapp::Store::new(store.clone(), p.table)
            });
            (p.id, g)
        })
        .chain([(
            grants::TILES,
            Arc::new(extapp::Store::new(store.clone(), crate::tiles::TABLE)) as Arc<dyn Grants>,
        )])
        .collect();
    batch.attach(tables, Arc::new(Bus(connection.clone())));
    let owners = follow_owners(connection.clone(), batch.clone()).await;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("permissions1: serving {NAME}");
            if let Some(owners) = owners {
                tokio::spawn(owners);
            }
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("permissions1: another process owns {NAME}; no Permissions1");
            None
        }
        Err(err) => {
            tracing::warn!("permissions1: cannot request {NAME}: {err}");
            None
        }
    }
}

/// Subscribes to connections leaving the bus; the future drops their cards
/// until strata-core stops.
async fn follow_owners(
    connection: Connection,
    batch: Arc<Batch>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("permissions1: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                batch.owner_gone(args.name());
            }
        }
    })
}

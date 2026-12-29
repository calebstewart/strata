//! `art.calebstew.Strata.Share1` on the session bus (see [`super`]) and
//! the signals it sends.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{Fd, OwnedValue, Value};
use zbus::Connection;

use super::{Item, Refused, Sharing, Signals, INTERFACE, MESSAGE_MAX, NAME, PATH, TABLE, VERSION};
use crate::extapp::{self, AppName, Approval, BoxFuture, CallerOf, ClaimError, ServerStatus};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// A refused call, as the app sees it.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "art.calebstew.Strata.Share1.Error")]
pub enum ShareError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownApp(String),
    InUse(String),
    Invalid(String),
    TooMany(String),
    Expired(String),
    Unavailable(String),
}

impl From<Refused> for ShareError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::InUse(m) => Self::InUse(m),
            Refused::Invalid(m) => Self::Invalid(m),
            Refused::TooMany(m) => Self::TooMany(m),
            Refused::Expired(m) => Self::Expired(m),
            Refused::Unavailable(m) => Self::Unavailable(m),
        }
    }
}

fn owned(value: Value<'_>) -> OwnedValue {
    // Only a value holding a file descriptor can fail to convert.
    OwnedValue::try_from(value).expect("a value without fds converts")
}

/// An item as `Offered` describes it (`a{sv}`): no descriptor. Keys only
/// grow.
pub fn described(i: &Item) -> HashMap<String, OwnedValue> {
    HashMap::from([
        ("mime".to_owned(), owned(Value::from(i.mime.as_str()))),
        ("name".to_owned(), owned(Value::from(i.name.as_str()))),
        ("size".to_owned(), owned(Value::from(i.size))),
    ])
}

/// An item as `Take` hands it over: described, with its `fd`.
fn handed(i: &Item, fd: OwnedFd) -> zbus::zvariant::Result<HashMap<String, OwnedValue>> {
    let mut d = described(i);
    d.insert(
        "fd".to_owned(),
        OwnedValue::try_from(Value::Fd(Fd::from(fd)))?,
    );
    Ok(d)
}

pub struct Service {
    sharing: Arc<Sharing>,
    caller_of: CallerOf,
    app_name: AppName,
}

#[zbus::interface(name = "art.calebstew.Strata.Share1")]
impl Service {
    #[zbus(property)]
    async fn version(&self) -> u32 {
        VERSION
    }

    /// The app's whole set of targets (`[]` removes them); returns
    /// "approved", "pending" or "denied".
    async fn set_targets(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        targets: Vec<HashMap<String, OwnedValue>>,
    ) -> Result<String, ShareError> {
        if extapp::message_size(&targets) > MESSAGE_MAX {
            return Err(ShareError::Invalid(format!(
                "the targets are at most {MESSAGE_MAX} bytes"
            )));
        }
        let sender = extapp::sender(&header)?;
        match extapp::check_claim(connection, &sender, &app_id, &self.caller_of).await {
            Ok(()) => {}
            Err(ClaimError::Bus(e)) => return Err(ShareError::ZBus(e)),
            Err(ClaimError::Unknown(m)) => {
                tracing::warn!("sendto: refused {app_id} from {sender}: {m}");
                return Err(ShareError::UnknownApp(m));
            }
        }
        let name = {
            let app_name = self.app_name.clone();
            let id = app_id.clone();
            tokio::task::spawn_blocking(move || app_name(&id))
                .await
                .unwrap_or_else(|_| app_id.clone())
        };
        let raw: Vec<_> = targets.iter().map(extapp::vals).collect();
        let approval = self
            .sharing
            .set(&sender, &app_id, &name, &raw)
            .await
            .inspect_err(|r| tracing::warn!("sendto: refused {app_id} from {sender}: {r:?}"))?;
        // The sender may have left while it was looked up, before it was
        // registered for its leaving to end.
        if extapp::left(connection, &sender).await {
            self.sharing.owner_gone(&sender);
        }
        Ok(approval.as_str().to_owned())
    }

    /// The items of the share `Offered` named, each with `fd` (h): once,
    /// within 5 s.
    async fn take(
        &self,
        #[zbus(header)] header: Header<'_>,
        share_id: String,
    ) -> Result<Vec<HashMap<String, OwnedValue>>, ShareError> {
        let sender = extapp::sender(&header)?;
        let items = self
            .sharing
            .take(&sender, &share_id)
            .await
            .inspect_err(|r| tracing::info!("sendto: Take refused for {sender}: {r:?}"))?;
        items
            .into_iter()
            .map(|(i, fd)| handed(&i, fd))
            .collect::<zbus::zvariant::Result<Vec<_>>>()
            .map_err(|e| ShareError::Unavailable(format!("cannot hand the items over: {e}")))
    }

    /// How the share went: "sent", "cancelled" or "failed" (with
    /// `message`, shown in the toast).
    async fn done(
        &self,
        #[zbus(header)] header: Header<'_>,
        share_id: String,
        outcome: String,
        message: String,
    ) -> Result<(), ShareError> {
        let sender = extapp::sender(&header)?;
        Ok(self
            .sharing
            .done(&sender, &share_id, &outcome, &message)
            .inspect_err(|r| tracing::info!("sendto: Done refused for {sender}: {r:?}"))?)
    }

    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn approval(emitter: &SignalEmitter<'_>, approval: &str) -> zbus::Result<()>;

    /// The user picked one of the app's targets. Sent to the app's
    /// connection only.
    #[zbus(signal)]
    async fn offered(
        emitter: &SignalEmitter<'_>,
        share_id: &str,
        target_id: &str,
        items: Vec<HashMap<String, OwnedValue>>,
        token: &str,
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
            tracing::debug!("sendto: cannot send {member} to {owner} ({err})");
        }
    }
}

impl Signals for Bus {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Approval", &(approval.as_str(),)).await;
        })
    }

    fn offered<'a>(
        &'a self,
        owner: &'a str,
        share: &'a str,
        target: &'a str,
        items: &'a [Item],
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let items: Vec<_> = items.iter().map(described).collect();
            self.emit(owner, "Offered", &(share, target, items, token))
                .await;
        })
    }
}

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    sharing: Arc<Sharing>,
    caller_of: CallerOf,
    app_name: AppName,
) -> Option<Connection> {
    let service = Service {
        sharing: sharing.clone(),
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
            tracing::warn!("sendto: no session bus ({err}); no Share1");
            sharing.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    let store = match PermissionStoreProxy::new(&connection).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("sendto: no permission store proxy ({err})");
            sharing.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    sharing.attach(
        Arc::new(extapp::Store::new(store.clone(), TABLE)),
        Arc::new(Bus(connection.clone())),
    );
    // Before the name: no app can set targets until both are followed.
    tokio::spawn(follow_store(store, sharing.clone()));
    let owners = follow_owners(connection.clone(), sharing.clone()).await;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("sendto: serving {NAME}");
            if let Some(owners) = owners {
                tokio::spawn(owners);
            }
            sharing.set_status(ServerStatus::Owned);
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("sendto: another process owns {NAME}; no Share1");
            sharing.set_status(ServerStatus::Taken);
            None
        }
        Err(err) => {
            tracing::warn!("sendto: cannot request {NAME}: {err}");
            sharing.set_status(ServerStatus::Unavailable);
            None
        }
    }
}

/// Subscribes to connections leaving the bus; the future ends their
/// targets and shares until strata-core stops.
async fn follow_owners(
    connection: Connection,
    sharing: Arc<Sharing>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("sendto: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                sharing.owner_gone(args.name());
            }
        }
    })
}

/// Follows the store's `Changed` for [`TABLE`]: a grant revoked or
/// forgotten in the palette takes effect at once.
async fn follow_store(store: PermissionStoreProxy<'static>, sharing: Arc<Sharing>) {
    let mut stream = match store.receive_changed_with_args(&[(0, TABLE)]).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("sendto: cannot follow the permission store ({err})");
            return;
        }
    };
    while let Some(signal) = stream.next().await {
        let Ok(a) = signal.args() else { continue };
        if *a.table() != TABLE {
            continue;
        }
        let apps = (!a.deleted()).then(|| a.permissions().clone());
        sharing.store_changed(a.id(), apps.as_ref()).await;
    }
}

//! `art.calebstew.Strata.Projects1` on the session bus (see [`super`]) and
//! the signals it sends.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{Projects, Record, Refused, Signals, INTERFACE, NAME, PATH, TABLE, VERSION};
use crate::extapp::{self, AppName, Approval, BoxFuture, CallerOf, ClaimError};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// A refused call, as the app sees it.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "art.calebstew.Strata.Projects1.Error")]
pub enum ProjectsError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownApp(String),
    InUse(String),
    NotRegistered(String),
    NotApproved(String),
    TooMany(String),
}

impl From<Refused> for ProjectsError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::InUse(m) => Self::InUse(m),
            Refused::NotRegistered(m) => Self::NotRegistered(m),
            Refused::NotApproved(m) => Self::NotApproved(m),
            Refused::TooMany(m) => Self::TooMany(m),
        }
    }
}

fn owned(value: Value<'_>) -> OwnedValue {
    // Only a value holding a file descriptor can fail to convert.
    OwnedValue::try_from(value).expect("a value without fds converts")
}

/// A record as the app reads it (`a{sv}`). Keys only grow.
pub fn dict(r: &Record) -> HashMap<String, OwnedValue> {
    let mut d = HashMap::from([
        ("id".to_owned(), owned(Value::from(r.id.as_str()))),
        ("name".to_owned(), owned(Value::from(r.name.as_str()))),
        ("path".to_owned(), owned(Value::from(r.path.as_str()))),
        ("open".to_owned(), owned(Value::from(r.open))),
        ("active".to_owned(), owned(Value::from(r.active))),
        ("home".to_owned(), owned(Value::from(r.home))),
    ]);
    if let Some(c) = &r.color {
        d.insert("color".to_owned(), owned(Value::from(c.as_str())));
    }
    if let Some(t) = r.last_opened {
        d.insert("last-opened".to_owned(), owned(Value::from(t)));
    }
    d
}

pub fn dicts(records: &[Record]) -> Vec<HashMap<String, OwnedValue>> {
    records.iter().map(dict).collect()
}

pub struct Service {
    projects: Arc<Projects>,
    caller_of: CallerOf,
    app_name: AppName,
}

#[zbus::interface(name = "art.calebstew.Strata.Projects1")]
impl Service {
    #[zbus(property)]
    async fn version(&self) -> u32 {
        VERSION
    }

    /// Names the connection's app id, once; returns "approved", "pending"
    /// or "denied".
    async fn register(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
    ) -> Result<String, ProjectsError> {
        let sender = extapp::sender(&header)?;
        let caller = match extapp::claim_caller(connection, &sender, &app_id, &self.caller_of).await
        {
            Ok(c) => c,
            Err(ClaimError::Bus(e)) => return Err(ProjectsError::ZBus(e)),
            Err(ClaimError::Unknown(m)) => {
                tracing::warn!("projects bus: refused {app_id} from {sender}: {m}");
                return Err(ProjectsError::UnknownApp(m));
            }
        };
        let name = {
            let app_name = self.app_name.clone();
            let id = app_id.clone();
            tokio::task::spawn_blocking(move || app_name(&id))
                .await
                .unwrap_or_else(|_| app_id.clone())
        };
        let approval = self
            .projects
            .register(&sender, &app_id, &name, caller.flatpak.is_some())
            .await
            .inspect_err(|r| {
                tracing::warn!("projects bus: refused {app_id} from {sender}: {r:?}")
            })?;
        // The sender may have left while it was looked up, before it was
        // registered for its leaving to end.
        if extapp::left(connection, &sender).await {
            self.projects.owner_gone(&sender);
        }
        Ok(approval.as_str().to_owned())
    }

    /// The projects (see docs/external-projects.md for the keys).
    async fn list(
        &self,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<Vec<HashMap<String, OwnedValue>>, ProjectsError> {
        let sender = extapp::sender(&header)?;
        Ok(dicts(&self.projects.list(&sender)?))
    }

    /// The project in front: its id, or "".
    async fn active(&self, #[zbus(header)] header: Header<'_>) -> Result<String, ProjectsError> {
        let sender = extapp::sender(&header)?;
        Ok(self.projects.active(&sender)?)
    }

    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn approval(emitter: &SignalEmitter<'_>, approval: &str) -> zbus::Result<()>;

    /// The whole list, as `List` returns it. Sent to approved apps'
    /// connections only.
    #[zbus(signal)]
    async fn projects_changed(
        emitter: &SignalEmitter<'_>,
        projects: Vec<HashMap<String, OwnedValue>>,
    ) -> zbus::Result<()>;

    /// The project in front, as `Active` returns it. Sent to approved
    /// apps' connections only.
    #[zbus(signal)]
    async fn active_changed(emitter: &SignalEmitter<'_>, project: &str) -> zbus::Result<()>;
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
            tracing::debug!("projects bus: cannot send {member} to {owner} ({err})");
        }
    }
}

impl Signals for Bus {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Approval", &(approval.as_str(),)).await;
        })
    }

    fn projects_changed<'a>(&'a self, owner: &'a str, records: &'a [Record]) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "ProjectsChanged", &(dicts(records),))
                .await;
        })
    }

    fn active_changed<'a>(&'a self, owner: &'a str, project: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "ActiveChanged", &(project,)).await;
        })
    }
}

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    projects: Arc<Projects>,
    caller_of: CallerOf,
    app_name: AppName,
) -> Option<Connection> {
    let service = Service {
        projects: projects.clone(),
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
            tracing::warn!("projects bus: no session bus ({err}); no Projects1");
            return None;
        }
    };
    let store = match PermissionStoreProxy::new(&connection).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("projects bus: no permission store proxy ({err})");
            return None;
        }
    };
    projects.attach(
        Arc::new(extapp::Store::new(store.clone(), TABLE)),
        Arc::new(Bus(connection.clone())),
    );
    // Before the name: no app can register until both are followed.
    tokio::spawn(follow_store(store, projects.clone()));
    let owners = follow_owners(connection.clone(), projects.clone()).await;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("projects bus: serving {NAME}");
            if let Some(owners) = owners {
                tokio::spawn(owners);
            }
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("projects bus: another process owns {NAME}; no Projects1");
            None
        }
        Err(err) => {
            tracing::warn!("projects bus: cannot request {NAME}: {err}");
            None
        }
    }
}

/// Subscribes to connections leaving the bus; the future ends their
/// registrations until strata-core stops.
async fn follow_owners(
    connection: Connection,
    projects: Arc<Projects>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("projects bus: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                projects.owner_gone(args.name());
            }
        }
    })
}

/// Follows the store's `Changed` for [`TABLE`]: a grant revoked or
/// forgotten in the palette takes effect at once.
async fn follow_store(store: PermissionStoreProxy<'static>, projects: Arc<Projects>) {
    let mut stream = match store.receive_changed_with_args(&[(0, TABLE)]).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("projects bus: cannot follow the permission store ({err})");
            return;
        }
    };
    while let Some(signal) = stream.next().await {
        let Ok(a) = signal.args() else { continue };
        if *a.table() != TABLE {
            continue;
        }
        let apps = (!a.deleted()).then(|| a.permissions().clone());
        projects.store_changed(a.id(), apps.as_ref()).await;
    }
}

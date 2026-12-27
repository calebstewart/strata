//! `art.calebstew.Strata.Commands1` on the session bus (see [`super`]) and
//! the signals it sends.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;
use zbus::Connection;

use super::{
    Commands, Refused, Signals, INTERFACE, MESSAGE_MAX, NAME, PATH, TABLE, VERSION,
    VIEW_MESSAGE_MAX,
};
use crate::extapp::{self, AppName, Approval, BoxFuture, CallerOf, ClaimError, ServerStatus, Val};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// A refused call, as the app sees it.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "art.calebstew.Strata.Commands1.Error")]
pub enum CommandError {
    #[zbus(error)]
    ZBus(zbus::Error),
    UnknownApp(String),
    InvalidCommand(String),
    TooMany(String),
    InUse(String),
    NotApproved(String),
    InvalidView(String),
    NoSuchView(String),
    Expired(String),
}

impl From<Refused> for CommandError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::InvalidCommand(m) => Self::InvalidCommand(m),
            Refused::TooMany(m) => Self::TooMany(m),
            Refused::InUse(m) => Self::InUse(m),
            Refused::InvalidView(m) => Self::InvalidView(m),
            Refused::NoSuchView(m) => Self::NoSuchView(m),
            Refused::Expired(m) => Self::Expired(m),
            Refused::NotApproved(m) => Self::NotApproved(m),
        }
    }
}

pub struct Service {
    commands: Arc<Commands>,
    caller_of: CallerOf,
    app_name: AppName,
}

#[zbus::interface(name = "art.calebstew.Strata.Commands1")]
impl Service {
    #[zbus(property)]
    async fn version(&self) -> u32 {
        VERSION
    }

    /// Replaces the app's commands with `commands`; `[]` removes them.
    /// Returns "approved", "pending" or "denied".
    async fn set_commands(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        app_id: String,
        commands: Vec<HashMap<String, OwnedValue>>,
    ) -> Result<String, CommandError> {
        if extapp::message_size(&commands) > MESSAGE_MAX {
            return Err(CommandError::InvalidCommand(format!(
                "the commands are at most {MESSAGE_MAX} bytes"
            )));
        }
        let sender = extapp::sender(&header)?;
        match extapp::check_claim(connection, &sender, &app_id, &self.caller_of).await {
            Ok(()) => {}
            Err(ClaimError::Bus(e)) => return Err(CommandError::ZBus(e)),
            Err(ClaimError::Unknown(m)) => {
                tracing::warn!("commands: refused {app_id} from {sender}: {m}");
                return Err(CommandError::UnknownApp(m));
            }
        }
        let name = {
            let app_name = self.app_name.clone();
            let id = app_id.clone();
            tokio::task::spawn_blocking(move || app_name(&id))
                .await
                .unwrap_or_else(|_| app_id.clone())
        };
        let raw: Vec<BTreeMap<String, Val>> = commands.iter().map(extapp::vals).collect();
        let approval = self
            .commands
            .set(&sender, &app_id, &name, &raw)
            .await
            .inspect_err(|r| {
                tracing::warn!("commands: refused {app_id} from {sender}: {r:?}");
            })?;
        // The sender may have left while it was looked up, before there were
        // commands for its leaving to end.
        if extapp::left(connection, &sender).await {
            self.commands.owner_gone(&sender);
        }
        Ok(approval.as_str().to_owned())
    }

    /// Opens a view for the user's pick `token` (from `Invoked` or `Chosen`);
    /// returns the view's id.
    async fn open_view(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        token: String,
        view: HashMap<String, OwnedValue>,
    ) -> Result<String, CommandError> {
        if extapp::message_size(&view) > VIEW_MESSAGE_MAX {
            return Err(CommandError::InvalidView(format!(
                "the view is at most {VIEW_MESSAGE_MAX} bytes"
            )));
        }
        let sender = extapp::sender(&header)?;
        let id = self
            .commands
            .open_view(&sender, &token, &extapp::vals(&view))
            .await
            .inspect_err(|r| {
                tracing::warn!("commands: refused a view from {sender}: {r:?}");
            })?;
        // The sender may have left meanwhile, before the view was there for
        // its leaving to mark.
        if extapp::left(connection, &sender).await {
            self.commands.owner_gone(&sender);
        }
        Ok(id)
    }

    /// Sets the keys of `changes` on the view; the others are kept.
    async fn update_view(
        &self,
        #[zbus(header)] header: Header<'_>,
        view_id: String,
        changes: HashMap<String, OwnedValue>,
    ) -> Result<(), CommandError> {
        if extapp::message_size(&changes) > VIEW_MESSAGE_MAX {
            return Err(CommandError::InvalidView(format!(
                "the changes are at most {VIEW_MESSAGE_MAX} bytes"
            )));
        }
        let sender = extapp::sender(&header)?;
        self.commands
            .update_view(&sender, &view_id, &extapp::vals(&changes))
            .inspect_err(|r| {
                tracing::warn!("commands: refused a view update from {sender}: {r:?}");
            })?;
        Ok(())
    }

    /// Closes the view and those above it; no `Dismissed` follows.
    async fn close_view(
        &self,
        #[zbus(header)] header: Header<'_>,
        view_id: String,
    ) -> Result<(), CommandError> {
        let sender = extapp::sender(&header)?;
        self.commands
            .close_view(&sender, &view_id)
            .inspect_err(|r| {
                tracing::warn!("commands: refused a view close from {sender}: {r:?}");
            })?;
        Ok(())
    }

    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn approval(emitter: &SignalEmitter<'_>, approval: &str) -> zbus::Result<()>;

    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn invoked(
        emitter: &SignalEmitter<'_>,
        command_id: &str,
        token: &str,
    ) -> zbus::Result<()>;

    /// The user chose an item; `token` is for the view it opens, if it does.
    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn chosen(
        emitter: &SignalEmitter<'_>,
        view_id: &str,
        item_id: &str,
        action: &str,
        token: &str,
    ) -> zbus::Result<()>;

    /// Sent to the app's connection only.
    #[zbus(signal)]
    async fn dismissed(
        emitter: &SignalEmitter<'_>,
        view_id: &str,
        reason: &str,
    ) -> zbus::Result<()>;

    /// What the user typed in a view with `filter` `app`; answer with an
    /// `UpdateView` whose `items` carry `serial`. Sent to the app's
    /// connection only.
    #[zbus(signal)]
    async fn query(
        emitter: &SignalEmitter<'_>,
        view_id: &str,
        text: &str,
        serial: u32,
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
            tracing::debug!("commands: cannot send {member} to {owner} ({err})");
        }
    }
}

impl Signals for Bus {
    fn approval<'a>(&'a self, owner: &'a str, approval: Approval) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Approval", &(approval.as_str(),)).await;
        })
    }

    fn invoked<'a>(
        &'a self,
        owner: &'a str,
        command: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Invoked", &(command, token)).await;
        })
    }

    fn chosen<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        item: &'a str,
        action: &'a str,
        token: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Chosen", &(view, item, action, token))
                .await;
        })
    }

    fn dismissed<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        reason: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Dismissed", &(view, reason)).await;
        })
    }

    fn query<'a>(
        &'a self,
        owner: &'a str,
        view: &'a str,
        text: &'a str,
        serial: u32,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.emit(owner, "Query", &(view, text, serial)).await;
        })
    }
}

/// Serves the service and asks for its name. Returns the connection while
/// the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    commands: Arc<Commands>,
    caller_of: CallerOf,
    app_name: AppName,
) -> Option<Connection> {
    let service = Service {
        commands: commands.clone(),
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
            tracing::warn!("commands: no session bus ({err}); no external commands");
            commands.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    let store = match PermissionStoreProxy::new(&connection).await {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("commands: no permission store proxy ({err})");
            commands.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    commands.attach(
        Arc::new(extapp::Store::new(store.clone(), TABLE)),
        Arc::new(Bus(connection.clone())),
    );
    // Before the name: no app can set commands until both are followed.
    tokio::spawn(follow_store(store, commands.clone()));
    let owners = follow_owners(connection.clone(), commands.clone()).await;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("commands: serving {NAME}");
            commands.set_status(ServerStatus::Owned);
            if let Some(owners) = owners {
                tokio::spawn(owners);
            }
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("commands: another process owns {NAME}; no external commands");
            commands.set_status(ServerStatus::Taken);
            None
        }
        Err(err) => {
            tracing::warn!("commands: cannot request {NAME}: {err}");
            commands.set_status(ServerStatus::Unavailable);
            None
        }
    }
}

/// Subscribes to connections leaving the bus; the future ends their
/// commands until strata-core stops.
async fn follow_owners(
    connection: Connection,
    commands: Arc<Commands>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("commands: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                commands.owner_gone(args.name());
            }
        }
    })
}

/// Follows the store's `Changed` for [`TABLE`]: a grant revoked or
/// forgotten in the palette takes effect at once.
async fn follow_store(store: PermissionStoreProxy<'static>, commands: Arc<Commands>) {
    let mut stream = match store.receive_changed_with_args(&[(0, TABLE)]).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("commands: cannot follow the permission store ({err})");
            return;
        }
    };
    while let Some(signal) = stream.next().await {
        let Ok(a) = signal.args() else { continue };
        if *a.table() != TABLE {
            continue;
        }
        let apps = (!a.deleted()).then(|| a.permissions().clone());
        commands.store_changed(a.id(), apps.as_ref()).await;
    }
}

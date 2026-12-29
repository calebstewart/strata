//! The D-Bus side of [`super::Tray`]: the watcher's interface, following
//! each item (its properties, its `New*` signals, its menu's changes, its
//! owner leaving), and the calls into items and menus ([`Bus`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Header;
use zbus::names::{BusName, InterfaceName};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{
    menu, registration, BoxFuture, CallError, Calls, Pixmap, Props, Refused, ServerStatus, Target,
    Tray, CALL_TIMEOUT, ITEM_INTERFACE, MENU_INTERFACE, WATCHER_NAME, WATCHER_PATH,
};

/// A burst of `New*` signals is read once, this long after its first.
const SETTLE: Duration = Duration::from_millis(100);
/// An item that registers before it serves its object is read again after
/// each of these.
const RETRIES: [Duration; 3] = [
    Duration::from_millis(0),
    Duration::from_millis(250),
    Duration::from_secs(1),
];

/// The owner's app, from its pid (see the module docs of [`super`]).
pub type AppOf = Arc<dyn Fn(u32) -> String + Send + Sync>;

/// The daemon's [`AppOf`]: the Flatpak, else the systemd scope.
pub fn proc_app_of(sandbox: Arc<dyn crate::portal::background::Sandbox>) -> AppOf {
    Arc::new(move |pid| {
        if let Some(app) = sandbox.app_of(i64::from(pid)) {
            return app;
        }
        std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
            .ok()
            .and_then(|c| crate::extapp::portal_unit_id(&c))
            .unwrap_or_default()
    })
}

struct Shared {
    tray: Arc<Tray>,
    app_of: AppOf,
    /// The task following each item, by id.
    followers: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    hosts: Mutex<Vec<String>>,
}

impl Shared {
    fn stop_following(&self, id: &str) {
        let handle = self
            .followers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        if let Some(h) = handle {
            h.abort();
        }
    }
}

pub struct Watcher {
    shared: Arc<Shared>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: String,
    ) -> zbus::fdo::Result<()> {
        let sender = header
            .sender()
            .map(|s| s.to_string())
            .ok_or_else(|| zbus::fdo::Error::Failed("no sender".into()))?;
        let dbus = zbus::fdo::DBusProxy::new(connection).await?;
        // A well-known name's owner, to check it is the sender's.
        let owner = match service.split('/').next() {
            Some(name) if !name.is_empty() && !name.starts_with(':') => {
                match BusName::try_from(name) {
                    Ok(n) => dbus.get_name_owner(n).await.ok().map(|o| o.to_string()),
                    Err(_) => None,
                }
            }
            _ => None,
        };
        let reg = registration(&service, &sender, owner.as_deref()).map_err(|err| {
            tracing::warn!("tray: refused registration {service:?} from {sender}: {err}");
            zbus::fdo::Error::InvalidArgs(err)
        })?;
        let pid = match BusName::try_from(sender.as_str()) {
            Ok(n) => dbus.get_connection_unix_process_id(n).await.unwrap_or(0),
            Err(_) => 0,
        };
        let app_of = self.shared.app_of.clone();
        let app_id =
            tokio::task::spawn_blocking(move || if pid > 0 { app_of(pid) } else { String::new() })
                .await
                .unwrap_or_default();
        if let Err(Refused::TooMany) = self.shared.tray.register(reg.clone(), app_id.clone()) {
            tracing::warn!("tray: too many items; refused {} from {sender}", reg.id);
            return Err(zbus::fdo::Error::LimitsExceeded(
                "too many tray items".into(),
            ));
        }
        tracing::info!(
            "tray: {} registered{}",
            reg.id,
            if app_id.is_empty() {
                String::new()
            } else {
                format!(" ({app_id})")
            }
        );
        self.shared.stop_following(&reg.id);
        let task = tokio::spawn(follow_item(
            connection.clone(),
            self.shared.clone(),
            reg.id.clone(),
            reg.item.clone(),
        ));
        self.shared
            .followers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(reg.id.clone(), task.abort_handle());
        // The sender may have left while it was looked up, before there was
        // an item for its leaving to remove: then nothing else would.
        let still_here = match BusName::try_from(sender.as_str()) {
            Ok(n) => dbus.name_has_owner(n).await.unwrap_or(true),
            Err(_) => true,
        };
        if !still_here {
            tracing::info!("tray: {} left while registering", reg.id);
            self.shared.tray.remove(&reg.id);
            self.shared.stop_following(&reg.id);
            return Ok(());
        }
        Self::status_notifier_item_registered(&emitter, &reg.id).await?;
        Ok(())
    }

    async fn register_status_notifier_host(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: String,
    ) -> zbus::fdo::Result<()> {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        tracing::info!("tray: another host registered ({service:?} from {sender})");
        {
            let mut hosts = self.shared.hosts.lock().unwrap_or_else(|e| e.into_inner());
            if hosts.len() < 16 && !hosts.contains(&sender) {
                hosts.push(sender);
            }
        }
        Self::status_notifier_host_registered(&emitter).await?;
        Ok(())
    }

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        self.shared.tray.ids()
    }

    /// strata-core is a host for as long as it serves the watcher.
    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    async fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Serves the watcher and asks for its name (see the module docs of
/// [`super`]). Returns the connection while the name is ours: keep it.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    tray: Arc<Tray>,
    app_of: AppOf,
) -> Option<Connection> {
    let shared = Arc::new(Shared {
        tray: tray.clone(),
        app_of,
        followers: Mutex::new(HashMap::new()),
        hosts: Mutex::new(Vec::new()),
    });
    let connection = match builder
        .serve_at(
            WATCHER_PATH,
            Watcher {
                shared: shared.clone(),
            },
        )
        .map(|b| b.build())
    {
        Ok(fut) => fut.await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("tray: no session bus ({err}); running without a tray");
            tray.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    tray.attach(Arc::new(Bus(connection.clone())));
    match connection
        .request_name_with_flags(WATCHER_NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("tray: serving {WATCHER_NAME}");
            tray.set_status(ServerStatus::Owned);
            tokio::spawn(follow_owners(connection.clone(), shared));
            Some(connection)
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!(
                "tray: another tray owns {WATCHER_NAME}; running without one \
                 (restart strata-core once it is gone)"
            );
            tray.set_status(ServerStatus::Taken);
            None
        }
        Err(err) => {
            tracing::warn!("tray: cannot request {WATCHER_NAME}: {err}");
            tray.set_status(ServerStatus::Unavailable);
            None
        }
    }
}

/// Drops the items of every connection that leaves the bus, and tells
/// whoever listens.
async fn follow_owners(connection: Connection, shared: Arc<Shared>) {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("tray: cannot follow the bus's names: {err}");
            return;
        }
    };
    let emitter = SignalEmitter::new(&connection, WATCHER_PATH).ok();
    while let Some(change) = changes.next().await {
        let Ok(args) = change.args() else {
            continue;
        };
        // Only a name being let go matters.
        if args.new_owner().is_some() {
            continue;
        }
        let name = args.name().to_string();
        if !name.starts_with(':') {
            // A well-known name an item registered by: the item goes with
            // it, even if its owner stays on the bus.
            let ids: Vec<String> = shared
                .tray
                .ids()
                .into_iter()
                .filter(|id| {
                    shared
                        .tray
                        .registration_of(id)
                        .is_some_and(|r| r.item.bus == name)
                })
                .collect();
            for id in ids {
                if shared.tray.remove(&id) {
                    gone(&shared, emitter.as_ref(), &id).await;
                }
            }
            continue;
        }
        {
            let mut hosts = shared.hosts.lock().unwrap_or_else(|e| e.into_inner());
            hosts.retain(|h| *h != name);
        }
        for id in shared.tray.remove_owner(&name) {
            gone(&shared, emitter.as_ref(), &id).await;
        }
    }
}

async fn gone(shared: &Shared, emitter: Option<&SignalEmitter<'_>>, id: &str) {
    tracing::info!("tray: {id} went away");
    shared.stop_following(id);
    if let Some(e) = emitter {
        let _ = Watcher::status_notifier_item_unregistered(e, id).await;
    }
}

/// Reads an item, then again after each burst of its signals; its menu's
/// changes bump the menu's revision. Ends when aborted (the item went).
async fn follow_item(connection: Connection, shared: Arc<Shared>, id: String, item: Target) {
    // Subscribed first, so nothing between the read and the subscription
    // is missed.
    let rule = |interface: &'static str, path: Option<&str>| {
        let mut b = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(item.bus.as_str())
            .ok()?
            .interface(interface)
            .ok()?;
        if let Some(p) = path {
            b = b.path(p.to_owned()).ok()?;
        }
        Some(b.build())
    };
    let item_signals = match rule(ITEM_INTERFACE, Some(&item.path)) {
        Some(r) => zbus::MessageStream::for_match_rule(r, &connection, Some(64))
            .await
            .ok(),
        None => None,
    };
    // Every menu signal of the item's connection: the menu path may change.
    let menu_signals = match rule(MENU_INTERFACE, None) {
        Some(r) => zbus::MessageStream::for_match_rule(r, &connection, Some(64))
            .await
            .ok(),
        None => None,
    };

    let mut read_ok = false;
    for wait in RETRIES {
        tokio::time::sleep(wait).await;
        match read_props(&connection, &item).await {
            Ok(props) => {
                apply(&shared, &id, props).await;
                read_ok = true;
                break;
            }
            Err(err) => tracing::debug!("tray: cannot read {id} yet: {err}"),
        }
    }
    if !read_ok {
        tracing::warn!("tray: {id} registered but cannot be read; not shown");
    }

    let (Some(mut items), mut menus) = (item_signals, menu_signals) else {
        tracing::warn!("tray: cannot follow {id}'s signals");
        return;
    };
    loop {
        tokio::select! {
            Some(_) = items.next() => {
                tokio::time::sleep(SETTLE).await;
                // The rest of the burst is in the read.
                while let Some(Some(_)) = futures_util::FutureExt::now_or_never(items.next()) {}
                match read_props(&connection, &item).await {
                    Ok(props) => apply(&shared, &id, props).await,
                    Err(err) => tracing::debug!("tray: cannot read {id}: {err}"),
                }
            }
            Some(Ok(msg)) = async {
                match menus.as_mut() {
                    Some(m) => m.next().await,
                    None => std::future::pending().await,
                }
            } => {
                let member = msg.header().member().map(|m| m.to_string()).unwrap_or_default();
                if matches!(member.as_str(), "LayoutUpdated" | "ItemsPropertiesUpdated") {
                    shared.tray.menu_changed(&id);
                }
            }
            else => break,
        }
    }
}

/// Stores what was read, its icon worked out off the executor: finding it
/// in an item's `IconThemePath` reads the disk.
async fn apply(shared: &Shared, id: &str, props: Props) {
    let icon = match shared.tray.prepare(id, &props) {
        super::Prepared::Unchanged => return,
        super::Prepared::Icon(icon) => icon,
        super::Prepared::Choose => {
            let files = shared.tray.files();
            let read = props.clone();
            tokio::task::spawn_blocking(move || super::icon::choose(&read, files.as_ref()))
                .await
                .unwrap_or_default()
        }
    };
    shared.tray.store_props(id, props, icon);
}

fn string(map: &HashMap<String, OwnedValue>, key: &str) -> String {
    map.get(key)
        .and_then(|v| <&str>::try_from(&**v).ok().map(str::to_owned))
        .or_else(|| {
            // `Menu` is an object path.
            map.get(key).and_then(|v| match &**v {
                Value::ObjectPath(p) => Some(p.to_string()),
                _ => None,
            })
        })
        .unwrap_or_default()
}

/// `a(iiay)`.
fn pixmaps(v: Option<&OwnedValue>) -> Vec<Pixmap> {
    let Some(Value::Array(a)) = v.map(|v| &**v) else {
        return Vec::new();
    };
    a.iter()
        .take(16)
        .filter_map(|e| {
            let Value::Structure(s) = e else { return None };
            match s.fields() {
                [Value::I32(w), Value::I32(h), Value::Array(bytes)] => {
                    if bytes.len() > super::PIXMAP_BYTES_MAX {
                        return None;
                    }
                    let argb = bytes
                        .iter()
                        .filter_map(|b| match b {
                            Value::U8(b) => Some(*b),
                            _ => None,
                        })
                        .collect();
                    Some(Pixmap {
                        width: *w,
                        height: *h,
                        argb,
                    })
                }
                _ => None,
            }
        })
        .collect()
}

/// `ToolTip`, `(sa(iiay)ss)`: its title and text.
fn tooltip(v: Option<&OwnedValue>) -> (String, String) {
    let Some(Value::Structure(s)) = v.map(|v| &**v) else {
        return Default::default();
    };
    match s.fields() {
        [_, _, Value::Str(title), Value::Str(text)] => (title.to_string(), text.to_string()),
        _ => Default::default(),
    }
}

pub fn props_from(all: &HashMap<String, OwnedValue>) -> Props {
    let (tooltip_title, tooltip_text) = tooltip(all.get("ToolTip"));
    Props {
        id: string(all, "Id"),
        title: string(all, "Title"),
        status: string(all, "Status"),
        icon_name: string(all, "IconName"),
        icon_theme_path: string(all, "IconThemePath"),
        icon_pixmap: pixmaps(all.get("IconPixmap")),
        attention_icon_name: string(all, "AttentionIconName"),
        attention_icon_pixmap: pixmaps(all.get("AttentionIconPixmap")),
        tooltip_title,
        tooltip_text,
        menu: string(all, "Menu"),
        item_is_menu: all
            .get("ItemIsMenu")
            .and_then(|v| bool::try_from(&**v).ok())
            .unwrap_or(false),
    }
}

async fn read_props(connection: &Connection, item: &Target) -> zbus::Result<Props> {
    let proxy = zbus::fdo::PropertiesProxy::builder(connection)
        .destination(item.bus.as_str())?
        .path(item.path.as_str())?
        .build()
        .await?;
    let all = tokio::time::timeout(
        CALL_TIMEOUT,
        proxy.get_all(InterfaceName::from_static_str_unchecked(ITEM_INTERFACE)),
    )
    .await
    .map_err(|_| zbus::Error::Failure("timed out".into()))??;
    Ok(props_from(&all))
}

/// [`Calls`] over a connection.
pub struct Bus(pub Connection);

impl Bus {
    async fn call<B>(
        &self,
        target: &Target,
        interface: &str,
        method: &str,
        body: &B,
    ) -> Result<zbus::Message, CallError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let call = self.0.call_method(
            Some(target.bus.as_str()),
            target.path.as_str(),
            Some(interface),
            method,
            body,
        );
        match tokio::time::timeout(CALL_TIMEOUT, call).await {
            Err(_) => Err(CallError::Timeout),
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(zbus::Error::MethodError(name, _, _)))
                if matches!(
                    name.as_str(),
                    "org.freedesktop.DBus.Error.UnknownMethod"
                        | "org.freedesktop.DBus.Error.NotSupported"
                ) =>
            {
                Err(CallError::Unsupported)
            }
            Ok(Err(zbus::Error::FDO(e)))
                if matches!(
                    *e,
                    zbus::fdo::Error::UnknownMethod(_) | zbus::fdo::Error::NotSupported(_)
                ) =>
            {
                Err(CallError::Unsupported)
            }
            Ok(Err(err)) => Err(CallError::Failed(err.to_string())),
        }
    }
}

impl Calls for Bus {
    fn activate(&self, item: &Target, x: i32, y: i32) -> BoxFuture<'_, Result<(), CallError>> {
        let item = item.clone();
        Box::pin(async move {
            self.call(&item, ITEM_INTERFACE, "Activate", &(x, y))
                .await
                .map(|_| ())
        })
    }

    fn secondary_activate(
        &self,
        item: &Target,
        x: i32,
        y: i32,
    ) -> BoxFuture<'_, Result<(), CallError>> {
        let item = item.clone();
        Box::pin(async move {
            self.call(&item, ITEM_INTERFACE, "SecondaryActivate", &(x, y))
                .await
                .map(|_| ())
        })
    }

    fn context_menu(&self, item: &Target, x: i32, y: i32) -> BoxFuture<'_, Result<(), CallError>> {
        let item = item.clone();
        Box::pin(async move {
            self.call(&item, ITEM_INTERFACE, "ContextMenu", &(x, y))
                .await
                .map(|_| ())
        })
    }

    fn scroll(
        &self,
        item: &Target,
        delta: i32,
        orientation: &str,
    ) -> BoxFuture<'_, Result<(), CallError>> {
        let item = item.clone();
        let orientation = orientation.to_owned();
        Box::pin(async move {
            self.call(
                &item,
                ITEM_INTERFACE,
                "Scroll",
                &(delta, orientation.as_str()),
            )
            .await
            .map(|_| ())
        })
    }

    fn layout(&self, menu: &Target, parent: i32) -> BoxFuture<'_, Result<menu::Node, CallError>> {
        let menu = menu.clone();
        Box::pin(async move {
            // Some menus fill themselves in on AboutToShow; many have none.
            match self
                .call(&menu, MENU_INTERFACE, "AboutToShow", &(parent,))
                .await
            {
                Ok(_) | Err(CallError::Unsupported) | Err(CallError::Failed(_)) => {}
                Err(CallError::Timeout) => return Err(CallError::Timeout),
            }
            let reply = self
                .call(
                    &menu,
                    MENU_INTERFACE,
                    "GetLayout",
                    &(parent, -1i32, Vec::<&str>::new()),
                )
                .await?;
            type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));
            let (_, (id, props, children)): Layout = reply
                .body()
                .deserialize()
                .map_err(|e| CallError::Failed(format!("bad layout: {e}")))?;
            Ok(menu::root(id, &props, &children))
        })
    }

    fn clicked(&self, menu: &Target, id: i32) -> BoxFuture<'_, Result<(), CallError>> {
        let menu = menu.clone();
        Box::pin(async move {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as u32)
                .unwrap_or(0);
            self.call(
                &menu,
                MENU_INTERFACE,
                "Event",
                &(id, "clicked", Value::from(0i32), now),
            )
            .await
            .map(|_| ())
        })
    }
}

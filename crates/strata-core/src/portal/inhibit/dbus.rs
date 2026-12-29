//! `org.freedesktop.impl.portal.Inhibit` on the bus, over [`Inhibits`].
//!
//! `Inhibit` replies at once and exports an `impl.portal.Request` at the
//! call's handle that stays until the frontend closes it (the app closed
//! it, or left the bus); #286's `request::run` takes its Request down when
//! the call ends, so the holder's is its own here. `CreateMonitor` makes an
//! `impl.portal.Session` with #286's [`Sessions`]. Calls on either are only
//! taken from the frontend connection that made them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::message::Header;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

use super::{BoxFuture, Bus, Inhibits, Portal, Request};
use crate::portal::callers::Callers;
use crate::portal::request::from_owner;
use crate::portal::session::Sessions;
use crate::portal::PATH;

/// The longest reason kept; the frontend already refuses longer ones.
const MAX_REASON: usize = 256;

pub struct InhibitPortal {
    core: Arc<Inhibits>,
    sessions: Arc<Sessions>,
    callers: Arc<Callers>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Inhibit")]
impl InhibitPortal {
    // The method's arguments are the interface's.
    #[allow(clippy::too_many_arguments)]
    async fn inhibit(
        &self,
        handle: OwnedObjectPath,
        app_id: String,
        _window: String,
        flags: u32,
        options: HashMap<String, OwnedValue>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<()> {
        self.callers.learn(&header, &handle, &app_id);
        let frontend = header.sender().map(|s| s.to_string());
        let reason: String = match options.get("reason").map(|v| &**v) {
            Some(Value::Str(s)) => s.as_str().chars().take(MAX_REASON).collect(),
            _ => String::new(),
        };
        let closed = Arc::new(AtomicBool::new(false));
        // Exported first, so a Close right after the reply finds it.
        let object = HeldRequest {
            core: self.core.clone(),
            handle: handle.to_string(),
            owner: frontend.clone(),
            closed: closed.clone(),
        };
        match server.at(&handle, object).await {
            Ok(true) => {}
            Ok(false) => {
                return Err(zbus::fdo::Error::Failed(format!(
                    "request handle {handle} is in use"
                )))
            }
            Err(err) => return Err(zbus::fdo::Error::Failed(err.to_string())),
        }
        let result = self
            .core
            .inhibit(Request {
                handle: handle.to_string(),
                frontend,
                app_id,
                flags,
                reason,
            })
            .await;
        if let Err(err) = result {
            let _ = server.remove::<HeldRequest, _>(&handle).await;
            return Err(zbus::fdo::Error::Failed(err));
        }
        // Closed while logind was answering: the Close found no holder yet.
        if closed.load(Ordering::SeqCst) {
            self.core.close(handle.as_str()).await;
        }
        Ok(())
    }

    async fn create_monitor(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        _window: String,
        #[zbus(header)] header: Header<'_>,
    ) -> u32 {
        self.callers.learn(&header, &handle, &app_id);
        let owner = header.sender().map(|s| s.to_string());
        let session = session_handle.to_string();
        if !self
            .sessions
            .create(
                session_handle,
                owner.clone(),
                on_close(self.core.clone(), session.clone()),
            )
            .await
        {
            return 2;
        }
        self.core.add_monitor(session, owner, app_id).await;
        0
    }

    async fn query_end_response(
        &self,
        session_handle: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
    ) {
        let sender = header.sender().map(|s| s.to_string());
        self.core
            .query_end_response(session_handle.as_str(), sender.as_deref())
            .await;
    }

    #[zbus(signal)]
    async fn state_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        state: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;
}

/// A monitor's session went (closed, or its frontend left).
fn on_close(core: Arc<Inhibits>, session: String) -> crate::portal::session::OnClose {
    Box::new(move || {
        tokio::spawn(async move { core.remove_monitor(&session).await });
    })
}

/// The Request a holder is exported at, until the frontend closes it.
struct HeldRequest {
    core: Arc<Inhibits>,
    handle: String,
    owner: Option<String>,
    closed: Arc<AtomicBool>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl HeldRequest {
    async fn close(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(object_server)] server: &ObjectServer,
    ) {
        if !from_owner(&header, self.owner.as_deref()) {
            tracing::warn!(
                "portal: Close on inhibit request {} from another connection; ignored",
                self.handle
            );
            return;
        }
        self.closed.store(true, Ordering::SeqCst);
        self.core.close(&self.handle).await;
        if let Err(err) = server.remove::<HeldRequest, _>(self.handle.as_str()).await {
            tracing::debug!("portal: removing inhibit request {}: {err}", self.handle);
        }
    }
}

struct DbusPortal {
    connection: Connection,
}

impl Portal for DbusPortal {
    fn state_changed(
        &self,
        session: String,
        screensaver_active: bool,
        state: u32,
    ) -> BoxFuture<'static, ()> {
        let connection = self.connection.clone();
        Box::pin(async move {
            let Ok(path) = ObjectPath::try_from(session.as_str()) else {
                return;
            };
            let emitter = match SignalEmitter::new(&connection, PATH) {
                Ok(e) => e,
                Err(err) => {
                    tracing::debug!("portal: StateChanged for {session}: {err}");
                    return;
                }
            };
            let mut values = HashMap::new();
            values.insert("screensaver-active", Value::from(screensaver_active));
            values.insert("session-state", Value::from(state));
            if let Err(err) = InhibitPortal::state_changed(&emitter, path, values).await {
                tracing::debug!("portal: StateChanged for {session}: {err}");
            }
        })
    }

    fn forget_request(&self, handle: String) -> BoxFuture<'static, ()> {
        let connection = self.connection.clone();
        Box::pin(async move {
            let _ = connection
                .object_server()
                .remove::<HeldRequest, _>(handle.as_str())
                .await;
        })
    }
}

struct DbusBus {
    proxy: zbus::fdo::DBusProxy<'static>,
}

impl Bus for DbusBus {
    fn has_owner<'a>(&'a self, name: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let Ok(bus_name) = zbus::names::BusName::try_from(name) else {
                return false;
            };
            match self.proxy.name_has_owner(bus_name).await {
                Ok(owned) => owned,
                Err(err) => {
                    tracing::warn!("inhibit: cannot ask the bus about {name}: {err}");
                    false
                }
            }
        })
    }
}

/// Serves the interface at [`PATH`] on `connection`, and brings back what
/// was held before a restart, before the backend's name is requested.
pub async fn serve(
    connection: &Connection,
    core: Arc<Inhibits>,
    sessions: Arc<Sessions>,
    callers: Arc<Callers>,
) -> zbus::Result<()> {
    connection
        .object_server()
        .at(
            PATH,
            InhibitPortal {
                core: core.clone(),
                sessions: sessions.clone(),
                callers,
            },
        )
        .await?;
    core.set_portal(Arc::new(DbusPortal {
        connection: connection.clone(),
    }));
    let bus = DbusBus {
        proxy: zbus::fdo::DBusProxy::new(connection).await?,
    };
    let recovered = core.recover(&bus).await;
    for (handle, owner) in recovered.requests {
        let object = HeldRequest {
            core: core.clone(),
            handle: handle.clone(),
            owner,
            closed: Arc::new(AtomicBool::new(false)),
        };
        if !matches!(
            connection.object_server().at(handle.as_str(), object).await,
            Ok(true)
        ) {
            tracing::warn!(
                "inhibit: cannot export {handle} again after a restart; its app cannot close it"
            );
        }
    }
    for (session, owner) in recovered.monitors {
        let Ok(path) = OwnedObjectPath::try_from(session.as_str()) else {
            continue;
        };
        if !sessions
            .create(path, owner, on_close(core.clone(), session.clone()))
            .await
        {
            tracing::warn!("inhibit: cannot export the monitor {session} again after a restart");
        }
    }
    tokio::spawn(follow_frontends(connection.clone(), core));
    Ok(())
}

/// A frontend that leaves the bus leaves nobody to close its requests.
async fn follow_frontends(connection: Connection, core: Arc<Inhibits>) {
    let Ok(proxy) = zbus::fdo::DBusProxy::new(&connection).await else {
        tracing::warn!("inhibit: cannot follow the bus; holders outlive a frontend restart");
        return;
    };
    let Ok(mut changes) = proxy.receive_name_owner_changed().await else {
        tracing::warn!("inhibit: cannot follow the bus; holders outlive a frontend restart");
        return;
    };
    while let Some(signal) = changes.next().await {
        let Ok(args) = signal.args() else { continue };
        if args.name().starts_with(':') && args.new_owner().is_none() {
            for handle in core.forget_frontend(args.name()).await {
                let _ = connection
                    .object_server()
                    .remove::<HeldRequest, _>(handle.as_str())
                    .await;
            }
        }
    }
}

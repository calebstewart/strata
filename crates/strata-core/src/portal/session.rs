//! `org.freedesktop.impl.portal.Session`, for the interfaces that keep
//! something open across calls (screencasts, global shortcuts, input
//! capture).
//!
//! An interface's `CreateSession` exports one at the `session_handle` the
//! frontend passes, with [`Sessions::create`]. It ends one of three ways:
//!
//! - the frontend calls `Close` (the app closed it, or went away; a `Close`
//!   from any other connection is ignored): the
//!   object goes, and the interface's `on_close` runs; no `Closed` is sent;
//! - strata ends it ([`Sessions::end`]): `Closed` is emitted first, then the
//!   object goes and `on_close` runs;
//! - the frontend's connection goes away (it restarted): every session it
//!   made ends as if closed, since nobody is left to close them.

#![allow(dead_code)] // The interfaces to come use these; the tests do now.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use futures_util::StreamExt;
use zbus::message::Header;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

/// What an interface does when its session ends.
pub type OnClose = Box<dyn FnOnce() + Send>;

struct Entry {
    /// The unique name of the frontend connection that made it.
    owner: Option<String>,
    on_close: Option<OnClose>,
}

pub struct Sessions {
    connection: Connection,
    sessions: Mutex<HashMap<OwnedObjectPath, Entry>>,
}

/// The exported object.
struct Session {
    path: OwnedObjectPath,
    sessions: Weak<Sessions>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    async fn close(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) {
        let Some(sessions) = self.sessions.upgrade() else {
            return;
        };
        // Only the connection that made it: session handles are predictable.
        if !super::request::from_owner(&header, sessions.owner(&self.path).as_deref()) {
            tracing::warn!(
                "portal: Close on session {} from another connection; ignored",
                self.path
            );
            return;
        }
        sessions.forget(server, &self.path).await;
    }

    #[zbus(signal)]
    async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(property)]
    fn version(&self) -> u32 {
        1
    }
}

impl Sessions {
    pub fn new(connection: Connection) -> Arc<Self> {
        Arc::new(Self {
            connection,
            sessions: Mutex::new(HashMap::new()),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<OwnedObjectPath, Entry>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Exports a session at `path` for the frontend connection `owner` (the
    /// call's sender). False when the path is in use or cannot be exported.
    pub async fn create(
        self: &Arc<Self>,
        path: OwnedObjectPath,
        owner: Option<String>,
        on_close: OnClose,
    ) -> bool {
        {
            let mut sessions = self.lock();
            if sessions.contains_key(&path) {
                return false;
            }
            sessions.insert(
                path.clone(),
                Entry {
                    owner,
                    on_close: Some(on_close),
                },
            );
        }
        let object = Session {
            path: path.clone(),
            sessions: Arc::downgrade(self),
        };
        match self.connection.object_server().at(&path, object).await {
            Ok(true) => true,
            result => {
                if let Err(err) = result {
                    tracing::warn!("portal: cannot export session {path}: {err}");
                }
                self.lock().remove(&path);
                false
            }
        }
    }

    fn owner(&self, path: &OwnedObjectPath) -> Option<String> {
        self.lock().get(path).and_then(|e| e.owner.clone())
    }

    pub fn contains(&self, path: &OwnedObjectPath) -> bool {
        self.lock().contains_key(path)
    }

    /// strata ends the session: `Closed`, then as [`Self::forget`].
    pub async fn end(&self, path: &OwnedObjectPath) {
        if !self.contains(path) {
            return;
        }
        match SignalEmitter::new(&self.connection, path.as_ref()) {
            Ok(emitter) => {
                if let Err(err) = Session::closed(&emitter).await {
                    tracing::debug!("portal: Closed for {path}: {err}");
                }
            }
            Err(err) => tracing::debug!("portal: Closed for {path}: {err}"),
        }
        self.forget(self.connection.object_server(), path).await;
    }

    /// Removes the object and runs the interface's `on_close`, once.
    async fn forget(&self, server: &ObjectServer, path: &OwnedObjectPath) {
        let Some(entry) = self.lock().remove(path) else {
            return;
        };
        if let Err(err) = server.remove::<Session, _>(path).await {
            tracing::debug!("portal: removing session {path}: {err}");
        }
        if let Some(on_close) = entry.on_close {
            on_close();
        }
    }

    /// Ends the sessions of a frontend connection that went away.
    pub async fn forget_owner(&self, owner: &str) {
        let paths: Vec<_> = self
            .lock()
            .iter()
            .filter(|(_, e)| e.owner.as_deref() == Some(owner))
            .map(|(p, _)| p.clone())
            .collect();
        for path in paths {
            tracing::debug!("portal: {owner} went away; ending session {path}");
            self.forget(self.connection.object_server(), &path).await;
        }
    }

    /// Follows `NameOwnerChanged` for connections that leave the bus.
    pub async fn follow_peers(self: Arc<Self>) {
        let proxy = match zbus::fdo::DBusProxy::new(&self.connection).await {
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(
                    "portal: cannot follow the bus ({err}); sessions outlive a frontend restart"
                );
                return;
            }
        };
        let mut changes = match proxy.receive_name_owner_changed().await {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!(
                    "portal: cannot follow the bus ({err}); sessions outlive a frontend restart"
                );
                return;
            }
        };
        while let Some(signal) = changes.next().await {
            let Ok(args) = signal.args() else { continue };
            // A unique name (":1.42") losing its owner is a connection gone.
            if args.name().starts_with(':') && args.new_owner().is_none() {
                self.forget_owner(args.name()).await;
            }
        }
    }
}

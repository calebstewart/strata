//! The D-Bus side of [`super::Shortcuts`]: the interface, version 2, and
//! its signals.

use std::collections::HashMap;
use std::sync::Arc;

use zbus::message::Header;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

use super::{Bound, BoxFuture, Emitter, Requested, Shortcuts};
use crate::portal::callers::Callers;
use crate::portal::dialog::Dialogs;
use crate::portal::request::{self, Response};
use crate::portal::session::Sessions;
use crate::portal::PATH;

pub struct Interface {
    pub core: Arc<Shortcuts>,
    pub dialogs: Arc<Dialogs>,
    pub sessions: Arc<Sessions>,
    pub callers: Arc<Callers>,
}

type Shortcut = (String, HashMap<String, OwnedValue>);

fn string(options: &HashMap<String, OwnedValue>, key: &str) -> String {
    options
        .get(key)
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default()
}

fn requested(shortcuts: Vec<Shortcut>) -> Vec<Requested> {
    shortcuts
        .into_iter()
        .map(|(id, options)| Requested {
            description: string(&options, "description"),
            preferred: string(&options, "preferred_trigger"),
            id,
        })
        .collect()
}

fn entries(list: &[Bound]) -> Vec<(String, HashMap<String, OwnedValue>)> {
    list.iter()
        .map(|b| {
            let mut options = HashMap::new();
            for (k, v) in [
                ("description", &b.description),
                ("trigger_description", &b.trigger),
            ] {
                if let Ok(v) = OwnedValue::try_from(Value::from(v.as_str())) {
                    options.insert(k.to_owned(), v);
                }
            }
            (b.id.clone(), options)
        })
        .collect()
}

fn with_shortcuts(list: &[Bound]) -> Response {
    let mut results = HashMap::new();
    if let Ok(v) = OwnedValue::try_from(Value::from(entries(list))) {
        results.insert("shortcuts".to_owned(), v);
    }
    Response::Success(results)
}

#[zbus::interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl Interface {
    async fn create_session(
        &self,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        _options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.callers.learn(&header, &handle, &app_id);
        let owner = header.sender().map(|s| s.to_string());
        tracing::info!(
            "shortcuts: session for {}",
            if app_id.is_empty() {
                "an app with no id"
            } else {
                &app_id
            }
        );
        let core = self.core.clone();
        let path = session_handle.clone();
        let on_close = Box::new(move || {
            tokio::spawn(async move { core.end_session(&path).await });
        });
        if !self
            .sessions
            .create(session_handle.clone(), owner.clone(), on_close)
            .await
        {
            return Response::Other.into_reply();
        }
        self.core.create_session(session_handle, app_id, owner);
        Response::Success(HashMap::new()).into_reply()
    }

    #[allow(clippy::too_many_arguments)]
    async fn bind_shortcuts(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        shortcuts: Vec<Shortcut>,
        parent_window: String,
        _options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let owner = header.sender().map(|s| s.to_string());
        let core = self.core.clone();
        let dialogs = self.dialogs.clone();
        let sender = owner.clone();
        request::run(server, handle, owner, async move {
            match core
                .bind_shortcuts(
                    &dialogs,
                    &session_handle,
                    sender.as_deref(),
                    requested(shortcuts),
                    parent_window,
                )
                .await
            {
                Ok(Some(list)) => with_shortcuts(&list),
                Ok(None) => Response::Cancelled,
                Err(()) => Response::Other,
            }
        })
        .await
        .into_reply()
    }

    async fn list_shortcuts(
        &self,
        #[zbus(header)] header: Header<'_>,
        _handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let sender = header.sender().map(|s| s.to_string());
        match self.core.list_session(&session_handle, sender.as_deref()) {
            Some(list) => with_shortcuts(&list),
            None => Response::Other,
        }
        .into_reply()
    }

    async fn configure_shortcuts(
        &self,
        #[zbus(header)] header: Header<'_>,
        session_handle: OwnedObjectPath,
        _parent_window: String,
        _options: HashMap<String, OwnedValue>,
    ) {
        let sender = header.sender().map(|s| s.to_string());
        self.core.configure(&session_handle, sender.as_deref());
    }

    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> zbus::Result<()>;

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        2
    }
}

/// Sends the signals on the backend's connection.
pub struct Signals(pub Connection);

impl Emitter for Signals {
    fn activated<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        id: &'a str,
        timestamp: u64,
        down: bool,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Ok(emitter) = SignalEmitter::new(&self.0, PATH) else {
                return;
            };
            let result = if down {
                Interface::activated(&emitter, session.as_ref(), id, timestamp, HashMap::new())
                    .await
            } else {
                Interface::deactivated(&emitter, session.as_ref(), id, timestamp, HashMap::new())
                    .await
            };
            if let Err(err) = result {
                tracing::debug!("shortcuts: signal for {session}: {err}");
            }
        })
    }

    fn changed<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        shortcuts: Vec<Bound>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Ok(emitter) = SignalEmitter::new(&self.0, PATH) else {
                return;
            };
            if let Err(err) =
                Interface::shortcuts_changed(&emitter, session.as_ref(), entries(&shortcuts)).await
            {
                tracing::debug!("shortcuts: ShortcutsChanged for {session}: {err}");
            }
        })
    }
}

//! The D-Bus side of [`super::Background`]: the interface, its signal, and
//! the frontend's `org.freedesktop.background.Monitor`, followed into the
//! `background` part.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use serde_json::{Map, Value as Json};
use zbus::message::Header;
use zbus::names::InterfaceName;
use zbus::object_server::{ObjectServer, SignalEmitter};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::Connection;

use super::{Background, BoxFuture, Emitter};
use crate::portal::dialog::Dialogs;
use crate::portal::request::{self, Response};
use crate::portal::PATH;

/// Where the frontend publishes the apps in the background.
pub const MONITOR_NAME: &str = "org.freedesktop.background.Monitor";
pub const MONITOR_PATH: &str = "/org/freedesktop/background/monitor";
const MONITOR_INTERFACE: &str = "org.freedesktop.background.Monitor";

pub struct Interface {
    pub core: Arc<Background>,
    pub dialogs: Arc<Dialogs>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Background")]
impl Interface {
    async fn get_app_state(&self) -> zbus::fdo::Result<HashMap<String, OwnedValue>> {
        // An error, not an empty map: the frontend would take every app for
        // one in the background.
        let states = self.core.app_states().await.map_err(|err| {
            tracing::warn!("background: cannot list windows: {err}");
            zbus::fdo::Error::Failed(format!("cannot list windows: {err}"))
        })?;
        Ok(states
            .into_iter()
            .map(|(id, state)| (id, OwnedValue::from(state)))
            .collect())
    }

    async fn notify_background(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        name: String,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let owner = header.sender().map(|s| s.to_string());
        tracing::info!("background: {app_id} runs with no window; asking");
        let dialogs = self.dialogs.clone();
        let (code, mut results) = request::run(server, handle, owner, async move {
            let result = super::notify(&dialogs, app_id, name).await;
            let mut results = HashMap::new();
            results.insert("result".to_owned(), OwnedValue::from(result));
            Response::Success(results)
        })
        .await
        .into_reply();
        // Every reply says "this time" unless a choice was made, even one
        // for a request that was closed or could not be exported: the
        // frontend reads only `result`.
        results
            .entry("result".to_owned())
            .or_insert_with(|| OwnedValue::from(super::ALLOW_ONCE));
        (code, results)
    }

    #[zbus(signal)]
    async fn running_applications_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Sends the signal on the backend's connection.
pub struct Signals(pub Connection);

impl Emitter for Signals {
    fn changed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let Ok(emitter) = SignalEmitter::new(&self.0, PATH) else {
                return;
            };
            if let Err(err) = Interface::running_applications_changed(&emitter).await {
                tracing::debug!("background: RunningApplicationsChanged: {err}");
            }
        })
    }
}

/// One `a{sv}` entry, its strings only.
fn strings(entry: HashMap<String, OwnedValue>) -> Map<String, Json> {
    entry
        .into_iter()
        .filter_map(|(k, v)| {
            let s = <&str>::try_from(&*v).ok()?.to_owned();
            Some((k, Json::String(s)))
        })
        .collect()
}

/// The frontend's `BackgroundApps` now; empty while it is not on the bus.
async fn read(connection: &Connection) -> Vec<super::App> {
    let entries = async {
        let proxy = zbus::fdo::PropertiesProxy::builder(connection)
            .destination(MONITOR_NAME)?
            .path(MONITOR_PATH)?
            .build()
            .await?;
        let value = proxy
            .get(
                InterfaceName::from_static_str_unchecked(MONITOR_INTERFACE),
                "BackgroundApps",
            )
            .await?;
        Ok::<_, zbus::Error>(
            Vec::<HashMap<String, OwnedValue>>::try_from(value).unwrap_or_default(),
        )
    }
    .await;
    match entries {
        Ok(entries) => super::apps(entries.into_iter().map(strings).collect()),
        Err(err) => {
            tracing::debug!("background: no BackgroundApps: {err}");
            Vec::new()
        }
    }
}

/// Keeps the `background` part to the frontend's `BackgroundApps`: read when
/// the frontend comes or goes and whenever the property changes.
pub async fn follow_monitor(connection: Connection, core: Arc<Background>) {
    let changes = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        let owners = dbus
            .receive_name_owner_changed_with_args(&[(0, MONITOR_NAME)])
            .await?;
        // A match on the path, from any sender: a rule on the well-known
        // name would follow its owner of the moment only.
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .path(MONITOR_PATH)?
            .build();
        let props = zbus::MessageStream::for_match_rule(rule, &connection, None).await?;
        Ok::<_, zbus::Error>((owners, props))
    }
    .await;
    let (mut owners, mut props) = match changes {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("background: cannot follow the frontend's BackgroundApps: {err}");
            return;
        }
    };
    core.set_apps(read(&connection).await);
    loop {
        tokio::select! {
            Some(_) = owners.next() => {}
            Some(_) = props.next() => {}
            else => break,
        }
        core.set_apps(read(&connection).await);
    }
}

/// Serves the interface at [`PATH`].
pub async fn serve(
    connection: &Connection,
    core: Arc<Background>,
    dialogs: Arc<Dialogs>,
) -> zbus::Result<bool> {
    connection
        .object_server()
        .at(PATH, Interface { core, dialogs })
        .await
}

//! The agent on the system bus (#438): `org.bluez.Agent1` at [`PATH`],
//! registered with BlueZ's `AgentManager1` as `KeyboardDisplay` and
//! requested as the default agent.
//!
//! **`KeyboardDisplay`**, as GNOME and KDE declare: a desktop has a screen
//! and a keyboard, and it lets BlueZ use the strongest method a device
//! supports (a code to compare, or one to type on a keyboard).
//!
//! **The default agent**, so requests and `AuthorizeService` calls strata
//! did not start come here and are refused, rather than going to whatever
//! agent is around. A pairing strata starts asks strata's agent either
//! way: it is `Pair()`'s caller.
//!
//! **bluetoothd restarting** forgets every agent, so a new owner of
//! `org.bluez` is registered with again; one with no owner (no adapter,
//! Bluetooth off in the NixOS config) leaves the agent `unavailable` until
//! one appears.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};
use zbus::Connection;

use super::{Agent, Ask, Bluez, BluezError, Device, Refusal, Reply, Show, Status};
use crate::polkit::helper::BoxFuture;

/// Where the agent is served.
pub const PATH: &str = "/org/strata/BluetoothAgent";

const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const CAPABILITY: &str = "KeyboardDisplay";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

impl From<Refusal> for Error {
    fn from(r: Refusal) -> Self {
        match r {
            Refusal::Rejected(why) => Self::Rejected(why),
            Refusal::Canceled(why) => Self::Canceled(why),
        }
    }
}

pub struct Interface(pub Arc<Agent>);

#[zbus::interface(name = "org.bluez.Agent1")]
impl Interface {
    /// BlueZ dropped the agent (it is shutting down, or another took the
    /// registration).
    async fn release(&self) {
        tracing::info!("bluetooth: BlueZ released the agent");
        self.0.set_status(Status::Unavailable);
    }

    async fn request_pin_code(&self, device: OwnedObjectPath) -> Result<super::Pin, Error> {
        match self.0.ask(device.as_str(), Ask::Pin).await? {
            Reply::Pin(pin) => Ok(pin),
            _ => Err(Error::Rejected("no PIN".into())),
        }
    }

    async fn display_pin_code(
        &self,
        device: OwnedObjectPath,
        pincode: String,
    ) -> Result<(), Error> {
        if self.0.show(device.as_str(), Show::Pin(pincode)) {
            Ok(())
        } else {
            Err(Error::Rejected("not a pairing strata started".into()))
        }
    }

    async fn request_passkey(&self, device: OwnedObjectPath) -> Result<u32, Error> {
        match self.0.ask(device.as_str(), Ask::Passkey).await? {
            Reply::Passkey(n) => Ok(n),
            _ => Err(Error::Rejected("no passkey".into())),
        }
    }

    async fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, entered: u16) {
        // Nothing to refuse with: BlueZ ignores this call's answer.
        self.0
            .show(device.as_str(), Show::Passkey { passkey, entered });
    }

    async fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
    ) -> Result<(), Error> {
        self.0.ask(device.as_str(), Ask::Confirm(passkey)).await?;
        Ok(())
    }

    async fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), Error> {
        self.0.ask(device.as_str(), Ask::Authorize).await?;
        Ok(())
    }

    async fn authorize_service(&self, device: OwnedObjectPath, _uuid: String) -> Result<(), Error> {
        if self.0.authorize_service(device.as_str()) {
            Ok(())
        } else {
            Err(Error::Rejected("not the device strata is pairing".into()))
        }
    }

    async fn cancel(&self) {
        self.0.bluez_cancel();
    }
}

#[zbus::proxy(
    interface = "org.bluez.AgentManager1",
    default_service = "org.bluez",
    default_path = "/org/bluez"
)]
trait AgentManager {
    fn register_agent(&self, agent: &ObjectPath<'_>, capability: &str) -> zbus::Result<()>;
    fn request_default_agent(&self, agent: &ObjectPath<'_>) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.bluez.Device1", default_service = "org.bluez")]
trait Device1 {
    fn pair(&self) -> zbus::Result<()>;
    fn cancel_pairing(&self) -> zbus::Result<()>;
    fn connect(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn trusted(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_trusted(&self, trusted: bool) -> zbus::Result<()>;
}

fn bluez_error(err: zbus::Error) -> BluezError {
    match err {
        zbus::Error::MethodError(name, message, _) => {
            BluezError::new(name.as_str(), message.unwrap_or_default())
        }
        zbus::Error::FDO(fdo) => BluezError::new("org.freedesktop.DBus.Error", fdo.to_string()),
        other => BluezError::new("", other.to_string()),
    }
}

/// A `Device1`'s properties as a [`Device`].
fn device(path: &str, props: &HashMap<String, OwnedValue>) -> Device {
    let text = |key: &str| {
        props
            .get(key)
            .and_then(|v| <&str>::try_from(&**v).ok())
            .unwrap_or_default()
            .to_owned()
    };
    let alias = text("Alias");
    Device {
        path: path.to_owned(),
        address: text("Address"),
        name: if alias.is_empty() {
            text("Name")
        } else {
            alias
        },
        icon: text("Icon"),
        paired: props
            .get("Paired")
            .and_then(|v| bool::try_from(&**v).ok())
            .unwrap_or(false),
    }
}

/// BlueZ on the agent's connection.
pub struct System(pub Connection);

impl System {
    async fn devices(&self) -> zbus::Result<Vec<Device>> {
        let manager = zbus::fdo::ObjectManagerProxy::builder(&self.0)
            .destination(BLUEZ)?
            .path("/")?
            .build()
            .await?;
        let objects = manager.get_managed_objects().await?;
        Ok(objects
            .iter()
            .filter_map(|(path, interfaces)| {
                let props = interfaces
                    .iter()
                    .find(|(name, _)| name.as_str() == DEVICE)?
                    .1;
                Some(device(path.as_str(), props))
            })
            .collect())
    }

    async fn proxy(&self, path: &str) -> zbus::Result<Device1Proxy<'static>> {
        Device1Proxy::builder(&self.0)
            .path(path.to_owned())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
    }
}

impl Bluez for System {
    fn find<'a>(&'a self, address: &'a str) -> BoxFuture<'a, Result<Option<Device>, BluezError>> {
        Box::pin(async move {
            let devices = self.devices().await.map_err(bluez_error)?;
            Ok(devices
                .into_iter()
                .find(|d| d.address.eq_ignore_ascii_case(address)))
        })
    }

    fn pair<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move { self.proxy(path).await?.pair().await }.map_err_bluez())
    }

    fn cancel_pairing<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move { self.proxy(path).await?.cancel_pairing().await }.map_err_bluez())
    }

    fn trust<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move { self.proxy(path).await?.set_trusted(true).await }.map_err_bluez())
    }

    fn connect<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move { self.proxy(path).await?.connect().await }.map_err_bluez())
    }
}

/// `.map_err(bluez_error)` on a future.
trait MapErrBluez: std::future::Future<Output = zbus::Result<()>> + Sized {
    fn map_err_bluez(self) -> impl std::future::Future<Output = Result<(), BluezError>> {
        async move { self.await.map_err(bluez_error) }
    }
}

impl<F: std::future::Future<Output = zbus::Result<()>>> MapErrBluez for F {}

/// Registers the agent at [`PATH`] and makes it the default.
async fn register(connection: &Connection) -> zbus::Result<()> {
    let manager = AgentManagerProxy::new(connection).await?;
    let path = ObjectPath::from_static_str_unchecked(PATH);
    manager.register_agent(&path, CAPABILITY).await?;
    manager.request_default_agent(&path).await
}

/// Serves the agent on the system bus and registers it with BlueZ, again
/// whenever bluetoothd comes back. Runs for the daemon's lifetime.
pub async fn run(agent: Arc<Agent>) {
    agent.set_status(Status::Starting);
    let connection = match zbus::connection::Builder::system()
        .and_then(|b| b.serve_at(PATH, Interface(agent.clone())))
    {
        Ok(builder) => builder.build().await,
        Err(err) => Err(err),
    };
    let connection = match connection {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("bluetooth: no system bus ({err}); strata's pairing agent is off");
            agent.set_status(Status::Unavailable);
            return;
        }
    };
    // bluetoothd's owner changes: subscribed before registering, so a
    // restart in between is not missed.
    let owners = match zbus::fdo::DBusProxy::new(&connection).await {
        Ok(proxy) => proxy
            .receive_name_owner_changed_with_args(&[(0, BLUEZ)])
            .await
            .ok(),
        Err(_) => None,
    };
    attempt(&agent, &connection).await;
    let Some(mut owners) = owners else {
        // The registration holds as long as the connection does (the
        // object server holds it only weakly, so it must not be dropped).
        tracing::warn!("bluetooth: cannot follow bluetoothd; a restart of it will not be noticed");
        std::future::pending::<()>().await;
        return;
    };
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else {
            continue;
        };
        if args.new_owner().is_some() {
            tracing::info!("bluetooth: bluetoothd started; registering again");
            attempt(&agent, &connection).await;
        } else {
            tracing::info!("bluetooth: bluetoothd went away");
            agent.attach(None);
            agent.set_status(Status::Unavailable);
        }
    }
    tracing::warn!("bluetooth: lost the system bus; strata's pairing agent is off");
    agent.attach(None);
    agent.set_status(Status::Unavailable);
    drop(connection);
}

async fn attempt(agent: &Agent, connection: &Connection) {
    match register(connection).await {
        Ok(()) => {
            tracing::info!("bluetooth: pairing agent registered as BlueZ's default");
            agent.attach(Some(Arc::new(System(connection.clone()))));
            agent.set_status(Status::Registered);
        }
        Err(err) => {
            // No bluetoothd is the usual reason: no adapter, or Bluetooth
            // off on this machine.
            tracing::info!("bluetooth: cannot register the pairing agent ({err})");
            agent.attach(None);
            agent.set_status(Status::Unavailable);
        }
    }
}

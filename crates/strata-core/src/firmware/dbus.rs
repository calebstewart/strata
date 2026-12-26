//! fwupd's daemon on the system bus (`org.freedesktop.fwupd` at `/`): its
//! devices (`GetDevices`), each updatable one's upgrades (`GetUpgrades`,
//! newest first), and its `Changed` signal, which it sends when its
//! metadata or its devices change.
//!
//! Asking may start the daemon: it is D-Bus activated. A device with no
//! upgrade answers with an error of fwupd's own (`NothingToDo`,
//! `NotSupported`): that device has nothing to announce. Only
//! `GetDevices` failing means fwupd cannot be asked.

use std::collections::HashMap;

use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{Fwupd, Upgrade};
use crate::polkit::helper::BoxFuture;

/// fwupd's device flag for a device it can update
/// (`FWUPD_DEVICE_FLAG_UPDATABLE`).
pub const UPDATABLE: u64 = 1 << 1;

#[zbus::proxy(
    interface = "org.freedesktop.fwupd",
    default_service = "org.freedesktop.fwupd",
    default_path = "/"
)]
trait Daemon {
    fn get_devices(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
    fn get_upgrades(&self, device_id: &str) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

type Dict = HashMap<String, OwnedValue>;

fn text(dict: &Dict, key: &str) -> String {
    dict.get(key)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default()
        .to_owned()
}

fn texts(dict: &Dict, key: &str) -> Vec<String> {
    match dict.get(key).map(|v| &**v) {
        Some(Value::Array(array)) => array
            .iter()
            .filter_map(|v| <&str>::try_from(v).ok())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// A device fwupd can update, as `GetDevices` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
}

/// The device, if fwupd can update it.
pub fn updatable(device: &Dict) -> Option<Device> {
    let flags = device
        .get("Flags")
        .and_then(|v| u64::try_from(&**v).ok())
        .unwrap_or(0);
    let id = text(device, "DeviceId");
    if flags & UPDATABLE == 0 || id.is_empty() {
        return None;
    }
    Some(Device {
        id,
        name: text(device, "Name"),
        vendor: text(device, "Vendor"),
        version: text(device, "Version"),
    })
}

/// The upgrade `release` offers for the device; None without a version.
pub fn upgrade(device: &Device, release: &Dict) -> Option<Upgrade> {
    let version = text(release, "Version");
    if version.is_empty() {
        return None;
    }
    Some(Upgrade {
        device_id: device.id.clone(),
        device: device.name.clone(),
        vendor: device.vendor.clone(),
        current: device.version.clone(),
        appstream_id: text(release, "AppstreamId"),
        name: text(release, "Name"),
        version,
        summary: text(release, "Summary"),
        issues: texts(release, "Issues"),
    })
}

/// fwupd on a system bus connection.
pub struct Dbus {
    connection: Connection,
}

impl Dbus {
    pub fn new(connection: Connection) -> Self {
        Self { connection }
    }

    async fn proxy(&self) -> zbus::Result<DaemonProxy<'static>> {
        DaemonProxy::builder(&self.connection)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
    }

    async fn ask(&self) -> zbus::Result<Vec<Upgrade>> {
        let proxy = self.proxy().await?;
        let mut upgrades = Vec::new();
        for device in proxy.get_devices().await?.iter().filter_map(updatable) {
            match proxy.get_upgrades(&device.id).await {
                // Newest first.
                Ok(releases) => upgrades.extend(releases.first().and_then(|r| upgrade(&device, r))),
                Err(err) => tracing::trace!("firmware: no upgrade for {}: {err}", device.id),
            }
        }
        Ok(upgrades)
    }

    /// Sends `()` to `tx` for each `Changed` fwupd sends, for the daemon's
    /// lifetime. Subscribing works with fwupd not running: the bus matches
    /// whoever owns the name when it sends.
    pub async fn follow(&self, tx: mpsc::Sender<()>) {
        let changes = match self.proxy().await {
            Ok(proxy) => proxy.receive_changed().await,
            Err(err) => Err(err),
        };
        let mut changes = match changes {
            Ok(changes) => changes,
            Err(err) => {
                tracing::debug!("firmware: cannot follow fwupd's changes: {err}");
                return;
            }
        };
        while changes.next().await.is_some() {
            // One waiting is as good as many.
            if let Err(mpsc::error::TrySendError::Closed(_)) = tx.try_send(()) {
                return;
            }
        }
    }
}

impl Fwupd for Dbus {
    fn upgrades(&self) -> BoxFuture<'_, Result<Vec<Upgrade>, String>> {
        Box::pin(async move { self.ask().await.map_err(|e| e.to_string()) })
    }
}

/// No system bus: fwupd cannot be asked.
pub struct Unavailable;

impl Fwupd for Unavailable {
    fn upgrades(&self) -> BoxFuture<'_, Result<Vec<Upgrade>, String>> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }
}

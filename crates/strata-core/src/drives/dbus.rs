//! UDisks2 on the system bus (`org.freedesktop.UDisks2`): its objects from
//! the ObjectManager at [`ROOT`], its signals (any under [`ROOT`]: objects
//! added and removed, properties changed), and the calls Mount, Unmount,
//! Unlock, Lock, PowerOff and Eject.
//!
//! [`drives`] reads the objects: a `Drive` object is a drive, each `Block`
//! whose `Drive` names it is on it (not one udisks marks `HintIgnore` or
//! `HintSystem`), and a cleartext device (a `Block` with a
//! `CryptoBackingDevice`) belongs to its container's volume.
//! Asking may start the daemon: it is D-Bus activated.

use std::collections::{BTreeMap, HashMap};

use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

use super::{Drive, Udisks, UdisksError, Volume};
use crate::polkit::helper::BoxFuture;
use crate::polkit::Secret;

pub const SERVICE: &str = "org.freedesktop.UDisks2";
pub const ROOT: &str = "/org/freedesktop/UDisks2";

const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";

/// The buses a drive on is one you unplug. Not "sdio": udisks says it of
/// every MMC device, built-in eMMC too. An SD card is `MediaRemovable`.
const REMOVABLE_BUSES: [&str; 2] = ["usb", "ieee1394"];

/// One interface's properties.
pub type Dict = HashMap<String, OwnedValue>;
/// An object's interfaces.
pub type Interfaces = HashMap<String, Dict>;
/// udisks' objects by path, as `GetManagedObjects` gives them.
pub type Objects = BTreeMap<String, Interfaces>;

fn flag(dict: &Dict, key: &str) -> bool {
    dict.get(key)
        .and_then(|v| bool::try_from(&**v).ok())
        .unwrap_or(false)
}

fn number(dict: &Dict, key: &str) -> u64 {
    dict.get(key)
        .and_then(|v| u64::try_from(&**v).ok())
        .unwrap_or(0)
}

fn text(dict: &Dict, key: &str) -> String {
    dict.get(key)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default()
        .to_owned()
}

/// An object path property; None for udisks' "/" (none).
fn object(dict: &Dict, key: &str) -> Option<String> {
    match dict.get(key).map(|v| &**v) {
        Some(Value::ObjectPath(path)) if path.as_str() != "/" => Some(path.to_string()),
        _ => None,
    }
}

/// A bytestring (`ay`, NUL-terminated) as text.
fn bytes_text(value: &Value<'_>) -> Option<String> {
    let Value::Array(array) = value else {
        return None;
    };
    let bytes: Vec<u8> = array
        .iter()
        .filter_map(|b| u8::try_from(b).ok())
        .take_while(|b| *b != 0)
        .collect();
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn path_text(dict: &Dict, key: &str) -> String {
    dict.get(key)
        .and_then(|v| bytes_text(v))
        .unwrap_or_default()
}

/// `MountPoints` (`aay`).
fn mount_points(dict: &Dict) -> Vec<String> {
    match dict.get("MountPoints").map(|v| &**v) {
        Some(Value::Array(array)) => array
            .iter()
            .filter_map(bytes_text)
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether udisks' drive is one strata announces.
pub fn removable(drive: &Dict) -> bool {
    flag(drive, "Removable")
        || flag(drive, "MediaRemovable")
        || REMOVABLE_BUSES.contains(&text(drive, "ConnectionBus").as_str())
}

/// The removable drives with a filesystem or container on them, by label.
pub fn drives(objects: &Objects) -> Vec<Drive> {
    // Cleartext devices by the container they unlock.
    let mut cleartext: HashMap<String, (&str, &Interfaces)> = HashMap::new();
    for (path, ifaces) in objects {
        if let Some(backing) = ifaces
            .get(BLOCK)
            .and_then(|b| object(b, "CryptoBackingDevice"))
        {
            cleartext.insert(backing, (path.as_str(), ifaces));
        }
    }
    let mut out = Vec::new();
    for (path, ifaces) in objects {
        let Some(d) = ifaces.get(DRIVE) else { continue };
        if !removable(d) {
            continue;
        }
        let mut volumes = Vec::new();
        for (block_path, block_ifaces) in objects {
            let Some(block) = block_ifaces.get(BLOCK) else {
                continue;
            };
            // `HintSystem`: udisks takes it for the system's own (a root
            // on eMMC, say), never for one plugged in.
            if object(block, "Drive").as_deref() != Some(path.as_str())
                || flag(block, "HintIgnore")
                || flag(block, "HintSystem")
            {
                continue;
            }
            let fs = block_ifaces.get(FILESYSTEM);
            let encrypted = block_ifaces.contains_key(ENCRYPTED);
            if fs.is_none() && !encrypted {
                continue;
            }
            let mut v = Volume {
                block: block_path.clone(),
                device: path_text(block, "Device"),
                label: text(block, "IdLabel"),
                kind: text(block, "IdType"),
                size: number(block, "Size"),
                encrypted,
                ..Volume::default()
            };
            if let Some(fs) = fs {
                v.filesystem = Some(block_path.clone());
                v.mounts = mount_points(fs);
            }
            if encrypted {
                if let Some((clear_path, clear_ifaces)) = cleartext.get(block_path.as_str()) {
                    v.cleartext = Some((*clear_path).to_owned());
                    if let Some(clear_block) = clear_ifaces.get(BLOCK) {
                        v.inner_kind = text(clear_block, "IdType");
                        if v.label.is_empty() {
                            v.label = text(clear_block, "IdLabel");
                        }
                    }
                    if let Some(clear_fs) = clear_ifaces.get(FILESYSTEM) {
                        v.filesystem = Some((*clear_path).to_owned());
                        v.mounts = mount_points(clear_fs);
                    }
                }
            }
            volumes.push(v);
        }
        if volumes.is_empty() {
            continue;
        }
        volumes.sort_by(|a, b| a.device.cmp(&b.device));
        out.push(Drive {
            id: path.clone(),
            vendor: text(d, "Vendor"),
            model: text(d, "Model"),
            size: number(d, "Size"),
            can_power_off: flag(d, "CanPowerOff"),
            ejectable: flag(d, "Ejectable"),
            volumes,
        });
    }
    out.sort_by_key(|d| (d.label().to_lowercase(), d.id.clone()));
    out
}

fn error(err: zbus::Error) -> UdisksError {
    match err {
        zbus::Error::MethodError(name, message, _) => {
            UdisksError::new(name.to_string(), message.unwrap_or_default())
        }
        other => UdisksError::new("", other.to_string()),
    }
}

type Options<'a> = HashMap<&'a str, Value<'a>>;

/// udisks on a system bus connection.
pub struct Dbus {
    connection: Connection,
}

impl Dbus {
    pub fn new(connection: Connection) -> Self {
        Self { connection }
    }

    async fn call<B, R>(
        &self,
        path: &str,
        iface: &str,
        method: &str,
        body: &B,
    ) -> Result<R, UdisksError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
    {
        let reply = self
            .connection
            .call_method(Some(SERVICE), path, Some(iface), method, body)
            .await
            .map_err(error)?;
        reply.body().deserialize::<R>().map_err(error)
    }

    async fn objects(&self) -> Result<Objects, UdisksError> {
        let objects: HashMap<OwnedObjectPath, Interfaces> = self
            .call(
                ROOT,
                "org.freedesktop.DBus.ObjectManager",
                "GetManagedObjects",
                &(),
            )
            .await?;
        Ok(objects
            .into_iter()
            .map(|(path, ifaces)| (path.to_string(), ifaces))
            .collect())
    }

    /// udisks' signals, from once this returns: called before the first
    /// look, so a drive plugged in meanwhile is not missed. Matching by
    /// name works with udisks not running yet.
    pub async fn subscribe(&self) -> Option<zbus::MessageStream> {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(SERVICE)
            .and_then(|b| b.path_namespace(ROOT))
            .map(|b| b.build());
        let stream = match rule {
            Ok(rule) => zbus::MessageStream::for_match_rule(rule, &self.connection, Some(64)).await,
            Err(err) => Err(err),
        };
        match stream {
            Ok(stream) => Some(stream),
            Err(err) => {
                tracing::debug!("drives: cannot follow udisks: {err}");
                None
            }
        }
    }

    /// Sends `()` to `tx` for each signal on `stream`, for the daemon's
    /// lifetime.
    pub async fn follow(mut stream: zbus::MessageStream, tx: mpsc::Sender<()>) {
        while stream.next().await.is_some() {
            // One waiting is as good as many.
            if let Err(mpsc::error::TrySendError::Closed(_)) = tx.try_send(()) {
                return;
            }
        }
    }
}

impl Udisks for Dbus {
    fn drives(&self) -> BoxFuture<'_, Result<Vec<Drive>, String>> {
        Box::pin(async move {
            self.objects()
                .await
                .map(|objects| drives(&objects))
                .map_err(|e| e.to_string())
        })
    }

    fn mount<'a>(&'a self, filesystem: &'a str) -> BoxFuture<'a, Result<String, UdisksError>> {
        Box::pin(async move {
            self.call(filesystem, FILESYSTEM, "Mount", &(Options::new(),))
                .await
        })
    }

    fn unmount<'a>(&'a self, filesystem: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call(filesystem, FILESYSTEM, "Unmount", &(Options::new(),))
                .await
        })
    }

    fn unlock<'a>(
        &'a self,
        block: &'a str,
        passphrase: &'a Secret,
    ) -> BoxFuture<'a, Result<String, UdisksError>> {
        Box::pin(async move {
            let cleartext: OwnedObjectPath = self
                .call(
                    block,
                    ENCRYPTED,
                    "Unlock",
                    &(passphrase.as_str(), Options::new()),
                )
                .await?;
            Ok(cleartext.to_string())
        })
    }

    fn lock<'a>(&'a self, block: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call(block, ENCRYPTED, "Lock", &(Options::new(),))
                .await
        })
    }

    fn power_off<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call(drive, DRIVE, "PowerOff", &(Options::new(),))
                .await
        })
    }

    fn eject<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move { self.call(drive, DRIVE, "Eject", &(Options::new(),)).await })
    }
}

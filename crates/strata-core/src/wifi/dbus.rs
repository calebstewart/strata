//! The system bus side of [`super::WifiService`]: NetworkManager's Wi-Fi
//! device, its access points and saved profiles, and the calls a join
//! makes.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt;
use zbus::fdo::PropertiesProxy;
use zbus::message::Type as MessageType;
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

use super::{AccessPoint, Backend, End, Found, Profile, Reply, Security};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

/// `NM_DEVICE_TYPE_WIFI`.
const DEVICE_TYPE_WIFI: u32 = 2;
// NMActiveConnectionState.
const ACTIVATED: u32 = 2;
const DEACTIVATED: u32 = 4;

/// How long a join may take, the password included, before strata stops
/// waiting (NetworkManager gives up on its own well before).
const WAIT: Duration = Duration::from_secs(300);

pub struct Dbus {
    connection: Connection,
}

impl Dbus {
    pub fn new(connection: Connection) -> Self {
        Self { connection }
    }
}

fn interface(name: &str) -> InterfaceName<'_> {
    InterfaceName::try_from(name).expect("a constant interface name")
}

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

async fn property(
    connection: &Connection,
    path: &str,
    iface: &str,
    name: &str,
) -> zbus::Result<OwnedValue> {
    PropertiesProxy::builder(connection)
        .destination(NM)?
        .path(path)?
        .build()
        .await?
        .get(interface(iface), name)
        .await
        .map_err(zbus::Error::from)
}

async fn u32_of(connection: &Connection, path: &str, iface: &str, name: &str) -> u32 {
    property(connection, path, iface, name)
        .await
        .ok()
        .and_then(|v| u32::try_from(&*v).ok())
        .unwrap_or(0)
}

async fn paths(
    connection: &Connection,
    path: &str,
    iface: &str,
    name: &str,
) -> zbus::Result<Vec<OwnedObjectPath>> {
    Ok(Vec::<OwnedObjectPath>::try_from(
        property(connection, path, iface, name).await?,
    )?)
}

async fn ssid_of(connection: &Connection, ap: &str) -> Option<Vec<u8>> {
    let value = property(connection, ap, ACCESS_POINT, "Ssid").await.ok()?;
    Vec::<u8>::try_from(value).ok()
}

/// The first Wi-Fi device.
async fn wifi_device(connection: &Connection) -> Result<String, String> {
    for device in paths(connection, NM_PATH, NM, "Devices").await.map_err(e)? {
        if u32_of(connection, device.as_str(), DEVICE, "DeviceType").await == DEVICE_TYPE_WIFI {
            return Ok(device.to_string());
        }
    }
    Err("no Wi-Fi device".into())
}

/// The strongest access point named `ssid` the device sees.
async fn access_point(connection: &Connection, device: &str, ssid: &[u8]) -> Option<AccessPoint> {
    let mut best: Option<(u8, AccessPoint)> = None;
    for ap in paths(connection, device, WIRELESS, "AccessPoints")
        .await
        .ok()?
    {
        let path = ap.as_str();
        if ssid_of(connection, path).await.as_deref() != Some(ssid) {
            continue;
        }
        let strength = property(connection, path, ACCESS_POINT, "Strength")
            .await
            .ok()
            .and_then(|v| u8::try_from(&*v).ok())
            .unwrap_or(0);
        let security = Security::from_ap(
            u32_of(connection, path, ACCESS_POINT, "Flags").await,
            u32_of(connection, path, ACCESS_POINT, "WpaFlags").await,
            u32_of(connection, path, ACCESS_POINT, "RsnFlags").await,
        );
        if best.as_ref().is_none_or(|(s, _)| strength > *s) {
            best = Some((
                strength,
                AccessPoint {
                    path: path.to_owned(),
                    security,
                },
            ));
        }
    }
    best.map(|(_, ap)| ap)
}

type Settings = HashMap<String, HashMap<String, OwnedValue>>;

/// A saved Wi-Fi profile for `ssid`.
async fn saved(connection: &Connection, ssid: &[u8]) -> Option<String> {
    let reply = connection
        .call_method(
            Some(NM),
            SETTINGS_PATH,
            Some(SETTINGS),
            "ListConnections",
            &(),
        )
        .await
        .ok()?;
    let list: Vec<OwnedObjectPath> = reply.body().deserialize().ok()?;
    for path in list {
        let Ok(reply) = connection
            .call_method(
                Some(NM),
                path.as_str(),
                Some(CONNECTION),
                "GetSettings",
                &(),
            )
            .await
        else {
            continue;
        };
        let Ok(settings) = reply.body().deserialize::<Settings>() else {
            continue;
        };
        let wireless = settings.get("802-11-wireless");
        let theirs = wireless
            .and_then(|w| w.get("ssid"))
            .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok());
        if theirs.as_deref() == Some(ssid) {
            return Some(path.to_string());
        }
    }
    None
}

/// The profile's settings, as `AddAndActivateConnection2` takes them. No
/// secret: NetworkManager asks its agents for it.
pub fn settings(profile: &Profile) -> HashMap<&'static str, HashMap<&'static str, Value<'static>>> {
    let mut out = HashMap::new();
    out.insert(
        "connection",
        HashMap::from([
            ("id", Value::from(profile.ssid.clone())),
            ("type", Value::from("802-11-wireless")),
            (
                "permissions",
                Value::from(vec![format!("user:{}:", profile.user)]),
            ),
        ]),
    );
    let mut wireless = HashMap::from([
        ("ssid", Value::from(profile.ssid.as_bytes().to_vec())),
        ("mode", Value::from("infrastructure")),
    ]);
    if profile.hidden {
        wireless.insert("hidden", Value::from(true));
    }
    out.insert("802-11-wireless", wireless);
    if let Some(key_mgmt) = profile.security.key_mgmt() {
        let mut security = HashMap::from([("key-mgmt", Value::from(key_mgmt))]);
        // Kept by NetworkManager (0), not by an agent.
        match profile.security {
            Security::Psk | Security::Sae => {
                security.insert("psk-flags", Value::from(0u32));
            }
            Security::Wep => {
                security.insert("wep-key-flags", Value::from(0u32));
            }
            _ => {}
        }
        out.insert("802-11-wireless-security", security);
    }
    out
}

impl Backend for Dbus {
    fn find(&self, ssid: &str) -> Reply<'_, Found> {
        let ssid = ssid.as_bytes().to_vec();
        Box::pin(async move {
            let c = &self.connection;
            let device = wifi_device(c).await?;
            Ok(Found {
                access_point: access_point(c, &device, &ssid).await,
                saved: saved(c, &ssid).await,
                device,
            })
        })
    }

    fn add_and_activate(
        &self,
        profile: &Profile,
        device: &str,
        access_point: Option<&str>,
    ) -> Reply<'_, (String, String)> {
        let settings = settings(profile);
        let device = device.to_owned();
        let ap = access_point.unwrap_or("/").to_owned();
        Box::pin(async move {
            let device = OwnedObjectPath::try_from(device).map_err(e)?;
            let ap = OwnedObjectPath::try_from(ap).map_err(e)?;
            // In memory until it is up: a failed join leaves nothing.
            let options = HashMap::from([("persist", Value::from("memory"))]);
            let reply = self
                .connection
                .call_method(
                    Some(NM),
                    NM_PATH,
                    Some(NM),
                    "AddAndActivateConnection2",
                    &(settings, device, ap, options),
                )
                .await
                .map_err(e)?;
            let (path, active, _): (
                OwnedObjectPath,
                OwnedObjectPath,
                HashMap<String, OwnedValue>,
            ) = reply.body().deserialize().map_err(e)?;
            Ok((path.to_string(), active.to_string()))
        })
    }

    fn activate(&self, path: &str, device: &str) -> Reply<'_, String> {
        let path = path.to_owned();
        let device = device.to_owned();
        Box::pin(async move {
            let path = OwnedObjectPath::try_from(path).map_err(e)?;
            let device = OwnedObjectPath::try_from(device).map_err(e)?;
            let none = OwnedObjectPath::try_from("/").map_err(e)?;
            let reply = self
                .connection
                .call_method(
                    Some(NM),
                    NM_PATH,
                    Some(NM),
                    "ActivateConnection",
                    &(path, device, none),
                )
                .await
                .map_err(e)?;
            let active: OwnedObjectPath = reply.body().deserialize().map_err(e)?;
            Ok(active.to_string())
        })
    }

    fn wait(&self, active: &str) -> Reply<'_, End> {
        let active = active.to_owned();
        Box::pin(async move {
            let c = &self.connection;
            // Subscribed before the state is read, so no change is missed.
            let rule = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .sender(NM)
                .map_err(e)?
                .interface(ACTIVE)
                .map_err(e)?
                .member("StateChanged")
                .map_err(e)?
                .path(active.clone())
                .map_err(e)?
                .build();
            let mut stream = MessageStream::for_match_rule(rule, c, None)
                .await
                .map_err(e)?;
            match property(c, &active, ACTIVE, "State").await {
                Ok(v) => match u32::try_from(&*v).unwrap_or(0) {
                    ACTIVATED => return Ok(End::Up),
                    DEACTIVATED => return Ok(End::Failed(0)),
                    _ => {}
                },
                // Gone already: it ended before it could be read.
                Err(_) => return Ok(End::Failed(0)),
            }
            let follow = async {
                while let Some(message) = stream.next().await {
                    let Ok(message) = message else { continue };
                    let Ok((state, reason)) = message.body().deserialize::<(u32, u32)>() else {
                        continue;
                    };
                    match state {
                        ACTIVATED => return Ok(End::Up),
                        DEACTIVATED => return Ok(End::Failed(reason)),
                        _ => {}
                    }
                }
                Err("lost the system bus".to_owned())
            };
            tokio::time::timeout(WAIT, follow)
                .await
                .unwrap_or_else(|_| Err("no answer".into()))
        })
    }

    fn save(&self, path: &str) -> Reply<'_, ()> {
        let path = path.to_owned();
        Box::pin(async move {
            self.connection
                .call_method(Some(NM), path.as_str(), Some(CONNECTION), "Save", &())
                .await
                .map(|_| ())
                .map_err(e)
        })
    }

    fn delete(&self, path: &str) -> Reply<'_, ()> {
        let path = path.to_owned();
        Box::pin(async move {
            self.connection
                .call_method(Some(NM), path.as_str(), Some(CONNECTION), "Delete", &())
                .await
                .map(|_| ())
                .map_err(e)
        })
    }
}

/// Without a system bus: every call fails.
pub struct Unavailable;

impl Backend for Unavailable {
    fn find(&self, _: &str) -> Reply<'_, Found> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn add_and_activate(
        &self,
        _: &Profile,
        _: &str,
        _: Option<&str>,
    ) -> Reply<'_, (String, String)> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn activate(&self, _: &str, _: &str) -> Reply<'_, String> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn wait(&self, _: &str) -> Reply<'_, End> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn save(&self, _: &str) -> Reply<'_, ()> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn delete(&self, _: &str) -> Reply<'_, ()> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }
}

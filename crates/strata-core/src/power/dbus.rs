//! The system bus side of [`super::PowerService`]: follows
//! power-profiles-daemon and the battery's UPower device, and sets them.
//!
//! power-profiles-daemon goes by `org.freedesktop.UPower.PowerProfiles`
//! since 0.20, and by `net.hadess.PowerProfiles` before (newer versions
//! answer to both); the first that answers is used. The battery is the
//! first UPower device that is a battery supplying the machine and
//! supports a charge threshold (UPower 1.90 and later).
//!
//! Properties are read whole (`GetAll`) on every change notice and every
//! change of the daemons' bus names, so a daemon that starts, stops or
//! restarts is picked up without a restart here.

use std::collections::HashMap;
use std::sync::Mutex;

use futures_util::stream::{select_all, BoxStream};
use futures_util::StreamExt;
use zbus::fdo::PropertiesProxy;
use zbus::message::Type as MessageType;
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

use super::{Backend, Charge, Hold, Profiles, Reply};
use crate::attention::battery;

/// power-profiles-daemon's names, paths and interfaces, newest first.
const PROFILES: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const DEVICES: &str = "/org/freedesktop/UPower/devices";

/// UPower's device type for a battery.
const TYPE_BATTERY: u32 = 2;

pub struct Dbus {
    connection: Connection,
    /// The index in [`PROFILES`] of the name that last answered.
    profiles: Mutex<usize>,
    /// The battery with a charge limit, once found.
    battery: Mutex<Option<OwnedObjectPath>>,
}

impl Dbus {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection,
            profiles: Mutex::new(0),
            battery: Mutex::new(None),
        }
    }

    fn battery(&self) -> Option<OwnedObjectPath> {
        self.battery
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Backend for Dbus {
    fn set_profile(&self, profile: &str) -> Reply<'_> {
        let profile = profile.to_owned();
        Box::pin(async move {
            let (name, path) = PROFILES[*self.profiles.lock().unwrap_or_else(|e| e.into_inner())];
            let props = properties(&self.connection, name, path)
                .await
                .map_err(|e| e.to_string())?;
            props
                .set(interface(name), "ActiveProfile", profile.as_str().into())
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn enable_charge_limit(&self, on: bool) -> Reply<'_> {
        Box::pin(async move {
            let path = self.battery().ok_or("no battery with a charge limit")?;
            self.connection
                .call_method(
                    Some(UPOWER),
                    &path,
                    Some(DEVICE),
                    "EnableChargeThreshold",
                    &(on,),
                )
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }
}

/// Without a system bus: every change fails.
pub struct Unavailable;

impl Backend for Unavailable {
    fn set_profile(&self, _: &str) -> Reply<'_> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn enable_charge_limit(&self, _: bool) -> Reply<'_> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }
}

fn interface(name: &str) -> InterfaceName<'_> {
    InterfaceName::try_from(name).expect("a constant interface name")
}

async fn properties<'a>(
    connection: &Connection,
    name: &'a str,
    path: &'a str,
) -> zbus::Result<PropertiesProxy<'a>> {
    PropertiesProxy::builder(connection)
        .destination(name)?
        .path(path)?
        .build()
        .await
}

async fn get_all(
    connection: &Connection,
    name: &str,
    path: &str,
    iface: &str,
) -> zbus::Result<HashMap<String, OwnedValue>> {
    Ok(properties(connection, name, path)
        .await?
        .get_all(interface(iface))
        .await?)
}

fn string(props: &HashMap<String, OwnedValue>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default()
        .to_owned()
}

fn boolean(props: &HashMap<String, OwnedValue>, key: &str) -> bool {
    props
        .get(key)
        .and_then(|v| bool::try_from(&**v).ok())
        .unwrap_or(false)
}

fn uint(props: &HashMap<String, OwnedValue>, key: &str) -> u32 {
    props
        .get(key)
        .and_then(|v| u32::try_from(&**v).ok())
        .unwrap_or(0)
}

/// An `aa{sv}` property as a list of maps.
fn dicts(props: &HashMap<String, OwnedValue>, key: &str) -> Vec<HashMap<String, OwnedValue>> {
    props
        .get(key)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<HashMap<String, OwnedValue>>::try_from(v).ok())
        .unwrap_or_default()
}

/// power-profiles-daemon's properties as [`Profiles`].
pub fn parse_profiles(props: &HashMap<String, OwnedValue>) -> Profiles {
    Profiles {
        active: string(props, "ActiveProfile"),
        available: dicts(props, "Profiles")
            .iter()
            .map(|p| string(p, "Profile"))
            .filter(|p| !p.is_empty())
            .collect(),
        degraded: string(props, "PerformanceDegraded"),
        holds: dicts(props, "ActiveProfileHolds")
            .iter()
            .map(|h| Hold {
                application: string(h, "ApplicationId"),
                profile: string(h, "Profile"),
                reason: string(h, "Reason"),
            })
            .collect(),
    }
}

/// A battery device's properties as [`Charge`], or None for a device that
/// is not a supplying battery with a charge threshold.
pub fn parse_charge(props: &HashMap<String, OwnedValue>) -> Option<Charge> {
    let battery = uint(props, "Type") == TYPE_BATTERY && boolean(props, "PowerSupply");
    if !battery || !boolean(props, "ChargeThresholdSupported") {
        return None;
    }
    Some(Charge {
        enabled: boolean(props, "ChargeThresholdEnabled"),
        end: uint(props, "ChargeEndThreshold"),
        // This one battery's state only: the line power is UPower's, not
        // the device's. Unplugging (what "charge to 100% once" waits for)
        // reads discharging on its own.
        power: battery::power(boolean(props, "IsPresent"), uint(props, "State"), None),
    })
}

/// A signal stream for `rule`, as a stream of the signals' paths.
async fn signals(
    connection: &Connection,
    rule: MatchRule<'static>,
) -> zbus::Result<BoxStream<'static, Option<String>>> {
    let stream = MessageStream::for_match_rule(rule, connection, None).await?;
    Ok(stream
        .map(|m| {
            m.ok()
                .and_then(|m| m.header().path().map(|p| p.to_string()))
        })
        .boxed())
}

fn owner_changed(name: &'static str) -> zbus::Result<MatchRule<'static>> {
    Ok(MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .add_arg(name)?
        .build())
}

fn properties_changed(iface: &'static str) -> zbus::Result<zbus::match_rule::Builder<'static>> {
    MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .add_arg(iface)
}

/// Follows power-profiles-daemon into `service` for the daemon's lifetime.
pub async fn follow_profiles(
    dbus: std::sync::Arc<Dbus>,
    service: std::sync::Arc<super::PowerService>,
) {
    if let Err(err) = profiles_loop(&dbus, &service).await {
        tracing::warn!("cannot follow power-profiles-daemon ({err}); no power profiles");
    }
}

async fn profiles_loop(dbus: &Dbus, service: &super::PowerService) -> zbus::Result<()> {
    let mut streams = Vec::new();
    for (name, path) in PROFILES {
        streams.push(signals(&dbus.connection, owner_changed(name)?).await?);
        streams.push(
            signals(
                &dbus.connection,
                properties_changed(name)?.path(path)?.build(),
            )
            .await?,
        );
    }
    let mut events = select_all(streams);
    loop {
        // Before reading: a profile strata sets meanwhile makes this
        // reading stale (PowerService::set_profiles_read).
        let read_at = service.profile_generation();
        let mut found = None;
        for (i, (name, path)) in PROFILES.iter().enumerate() {
            if let Ok(props) = get_all(&dbus.connection, name, path, name).await {
                found = Some((i, parse_profiles(&props)));
                break;
            }
        }
        if let Some((i, _)) = &found {
            *dbus.profiles.lock().unwrap_or_else(|e| e.into_inner()) = *i;
        }
        service
            .set_profiles_read(found.map(|(_, p)| p), read_at)
            .await;
        if events.next().await.is_none() {
            return Ok(());
        }
    }
}

/// The first battery with a charge threshold.
async fn find_battery(connection: &Connection) -> zbus::Result<Option<OwnedObjectPath>> {
    let reply = connection
        .call_method(
            Some(UPOWER),
            UPOWER_PATH,
            Some(UPOWER),
            "EnumerateDevices",
            &(),
        )
        .await?;
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize()?;
    for path in paths {
        if let Ok(props) = get_all(connection, UPOWER, path.as_str(), DEVICE).await {
            if parse_charge(&props).is_some() {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

/// Follows the battery's charge limit into `service` for the daemon's
/// lifetime.
pub async fn follow_charge(
    dbus: std::sync::Arc<Dbus>,
    service: std::sync::Arc<super::PowerService>,
) {
    if let Err(err) = charge_loop(&dbus, &service).await {
        tracing::warn!("cannot follow the battery's charge limit ({err}); no charge limit");
    }
}

/// What a signal from `path` asks of the charge follower, given the battery
/// it follows: `Some(true)` to look for the battery again, `Some(false)` to
/// read it again, `None` to keep waiting.
///
/// Another device's change is nothing to a follower with a battery. Without
/// one, any device's change is a reason to look again: a battery listed late
/// (hot-added) or that only now reports a threshold. A signal from anywhere
/// else (UPower's owner changing, its DeviceAdded or DeviceRemoved) is too.
pub fn after_signal(path: Option<&str>, battery: Option<&str>) -> Option<bool> {
    match (path, battery) {
        (Some(p), Some(b)) if p.starts_with(DEVICES) => (p == b).then_some(false),
        _ => Some(true),
    }
}

async fn charge_loop(dbus: &Dbus, service: &super::PowerService) -> zbus::Result<()> {
    let owner = signals(&dbus.connection, owner_changed(UPOWER)?).await?;
    // Every device's changes: the battery's path is only known once found.
    let changes = signals(
        &dbus.connection,
        properties_changed(DEVICE)?.path_namespace(DEVICES)?.build(),
    )
    .await?;
    // A device added or removed.
    let devices = signals(
        &dbus.connection,
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(UPOWER)?
            .path(UPOWER_PATH)?
            .build(),
    )
    .await?;
    // An owner change carries the bus's own path, and UPower's own signals
    // its own, never a device's.
    let mut events = select_all([owner, changes, devices]);
    let mut find = true;
    loop {
        if find {
            let path = find_battery(&dbus.connection).await.unwrap_or_else(|err| {
                tracing::debug!("no UPower devices: {err}");
                None
            });
            *dbus.battery.lock().unwrap_or_else(|e| e.into_inner()) = path;
        }
        // Before reading: a change strata asks for meanwhile makes this
        // reading stale (PowerService::set_charge_read).
        let read_at = service.generation();
        let charge = match dbus.battery() {
            Some(path) => get_all(&dbus.connection, UPOWER, path.as_str(), DEVICE)
                .await
                .ok()
                .and_then(|p| parse_charge(&p)),
            None => None,
        };
        service.set_charge_read(charge, read_at).await;
        // Wait for a change to the battery, or to UPower itself.
        find = loop {
            let Some(path) = events.next().await else {
                return Ok(());
            };
            let battery = dbus.battery().map(|p| p.to_string());
            if let Some(find) = after_signal(path.as_deref(), battery.as_deref()) {
                break find;
            }
        };
    }
}

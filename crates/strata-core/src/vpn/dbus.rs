//! The system bus side of [`super::VpnService`]: follows NetworkManager's
//! saved connections and active ones, and brings them up and down.
//!
//! Everything is read again on each change notice (a connection added,
//! removed or edited; the active connections changing; an active one
//! changing state) and on each change of NetworkManager's bus name, so a
//! restart is picked up without one here. Notices that come together are
//! read once. The saved connections' settings are only read again when
//! they may have changed: a settings notice, a new owner, or a connection
//! changing state (which moves its last-used time).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{select_all, BoxStream};
use futures_util::{FutureExt, StreamExt};
use zbus::fdo::PropertiesProxy;
use zbus::message::Type as MessageType;
use zbus::names::InterfaceName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, Message, MessageStream};

use super::{plugin_kind, Active, Backend, Reading, Reply, Saved, State, VpnService};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const ACTIVE_PATHS: &str = "/org/freedesktop/NetworkManager/ActiveConnection";

/// How long to wait for more notices after one, so a burst is read once.
const SETTLE: Duration = Duration::from_millis(100);

pub struct Dbus {
    connection: Connection,
}

impl Dbus {
    pub fn new(connection: Connection) -> Self {
        Self { connection }
    }
}

impl Backend for Dbus {
    fn activate(&self, path: &str) -> Reply<'_, String> {
        let path = path.to_owned();
        Box::pin(async move {
            let connection = OwnedObjectPath::try_from(path).map_err(|e| e.to_string())?;
            let none = OwnedObjectPath::try_from("/").expect("the root path");
            let reply = self
                .connection
                .call_method(
                    Some(NM),
                    NM_PATH,
                    Some(NM),
                    "ActivateConnection",
                    &(connection, none.clone(), none),
                )
                .await
                .map_err(|e| e.to_string())?;
            let active: OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
            Ok(active.to_string())
        })
    }

    fn deactivate(&self, path: &str) -> Reply<'_, ()> {
        let path = path.to_owned();
        Box::pin(async move {
            let active = OwnedObjectPath::try_from(path).map_err(|e| e.to_string())?;
            self.connection
                .call_method(
                    Some(NM),
                    NM_PATH,
                    Some(NM),
                    "DeactivateConnection",
                    &(active,),
                )
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    }
}

/// Without a system bus: every call fails.
pub struct Unavailable;

impl Backend for Unavailable {
    fn activate(&self, _: &str) -> Reply<'_, String> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }

    fn deactivate(&self, _: &str) -> Reply<'_, ()> {
        Box::pin(async { Err("no system bus".to_owned()) })
    }
}

type Settings = HashMap<String, HashMap<String, OwnedValue>>;

fn setting<'a>(settings: &'a Settings, group: &str, key: &str) -> Option<&'a OwnedValue> {
    settings.get(group).and_then(|g| g.get(key))
}

fn string_in(settings: &Settings, group: &str, key: &str) -> String {
    setting(settings, group, key)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default()
        .to_owned()
}

/// A connection's settings (`GetSettings`) as a saved VPN, or None for any
/// other kind of connection.
pub fn parse_saved(path: &str, settings: &Settings) -> Option<Saved> {
    let kind = match string_in(settings, "connection", "type").as_str() {
        "wireguard" => "WireGuard",
        "vpn" => plugin_kind(&string_in(settings, "vpn", "service-type")),
        _ => return None,
    };
    let uuid = string_in(settings, "connection", "uuid");
    if uuid.is_empty() {
        return None;
    }
    Some(Saved {
        uuid,
        name: string_in(settings, "connection", "id"),
        kind: kind.to_owned(),
        last_used: setting(settings, "connection", "timestamp")
            .and_then(|v| u64::try_from(&**v).ok())
            .unwrap_or(0),
        path: path.to_owned(),
    })
}

/// An active connection's properties, or None without a uuid.
pub fn parse_active(path: &str, props: &HashMap<String, OwnedValue>) -> Option<Active> {
    let uuid = props
        .get("Uuid")
        .and_then(|v| <&str>::try_from(&**v).ok())
        .filter(|u| !u.is_empty())?;
    let state = props
        .get("State")
        .and_then(|v| u32::try_from(&**v).ok())
        .unwrap_or(0);
    Some(Active {
        path: path.to_owned(),
        uuid: uuid.to_owned(),
        state: State::from_nm(state),
    })
}

fn interface(name: &str) -> InterfaceName<'_> {
    InterfaceName::try_from(name).expect("a constant interface name")
}

async fn properties<'a>(
    connection: &Connection,
    path: &'a str,
) -> zbus::Result<PropertiesProxy<'a>> {
    PropertiesProxy::builder(connection)
        .destination(NM)?
        .path(path)?
        .build()
        .await
}

async fn read_saved(connection: &Connection) -> zbus::Result<Vec<Saved>> {
    let reply = connection
        .call_method(
            Some(NM),
            SETTINGS_PATH,
            Some(SETTINGS),
            "ListConnections",
            &(),
        )
        .await?;
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize()?;
    let mut saved = Vec::new();
    for path in paths {
        // One removed meanwhile is just not there.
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
        saved.extend(parse_saved(path.as_str(), &settings));
    }
    Ok(saved)
}

async fn read_active(connection: &Connection, saved: &[Saved]) -> zbus::Result<Vec<Active>> {
    let value = properties(connection, NM_PATH)
        .await?
        .get(interface(NM), "ActiveConnections")
        .await?;
    let paths = Vec::<OwnedObjectPath>::try_from(value)?;
    let mut active = Vec::new();
    for path in paths {
        let Ok(props) = async {
            properties(connection, path.as_str())
                .await?
                .get_all(interface(ACTIVE))
                .await
                .map_err(zbus::Error::from)
        }
        .await
        else {
            continue;
        };
        if let Some(a) = parse_active(path.as_str(), &props) {
            // One that has ended (NetworkManager lists it a moment longer)
            // is not up: a new one for the same connection may be.
            if a.state != State::Off && saved.iter().any(|s| s.uuid == a.uuid) {
                active.push(a);
            }
        }
    }
    Ok(active)
}

async fn signals(
    connection: &Connection,
    rule: MatchRule<'static>,
) -> zbus::Result<BoxStream<'static, Message>> {
    let stream = MessageStream::for_match_rule(rule, connection, None).await?;
    Ok(stream.filter_map(|m| async move { m.ok() }).boxed())
}

fn rules() -> zbus::Result<Vec<MatchRule<'static>>> {
    Ok(vec![
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(NM)?
            .build(),
        // NewConnection, ConnectionRemoved.
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(SETTINGS)?
            .path(SETTINGS_PATH)?
            .build(),
        // A saved connection edited (Updated) or removed (Removed).
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(CONNECTION)?
            .path_namespace(SETTINGS_PATH)?
            .build(),
        // The active connections.
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .path(NM_PATH)?
            .add_arg(NM)?
            .build(),
        // An active connection's state, with the reason.
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface(ACTIVE)?
            .member("StateChanged")?
            .path_namespace(ACTIVE_PATHS)?
            .build(),
    ])
}

/// Follows NetworkManager into `service` for the daemon's lifetime.
pub async fn follow(dbus: Arc<Dbus>, service: Arc<VpnService>) {
    if let Err(err) = follow_loop(&dbus.connection, &service).await {
        tracing::warn!("cannot follow NetworkManager ({err}); no VPN");
    }
}

/// What a notice asks the follower to read again: the saved connections'
/// settings too (`Some(true)`), only the active ones (`Some(false)`), or
/// nothing (`None`: not from NetworkManager, whose unique name is
/// `owner`).
async fn handle(service: &VpnService, message: &Message, owner: Option<&str>) -> Option<bool> {
    let header = message.header();
    let sender = header.sender().map(|s| s.to_string());
    let from_bus = sender.as_deref() == Some("org.freedesktop.DBus");
    if !from_bus && (owner.is_none() || sender.as_deref() != owner) {
        return None;
    }
    let iface = header
        .interface()
        .map(|i| i.to_string())
        .unwrap_or_default();
    let member = header.member().map(|m| m.to_string()).unwrap_or_default();
    if iface == ACTIVE && member == "StateChanged" {
        if let (Some(path), Ok((state, reason))) =
            (header.path(), message.body().deserialize::<(u32, u32)>())
        {
            service.active_changed(path.as_str(), state, reason).await;
        }
        return Some(true);
    }
    Some(iface != "org.freedesktop.DBus.Properties")
}

/// NetworkManager's unique name on the bus, or None while it is not there.
async fn owner(connection: &Connection) -> Option<String> {
    let reply = connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &(NM,),
        )
        .await
        .ok()?;
    reply.body().deserialize::<String>().ok()
}

async fn follow_loop(connection: &Connection, service: &VpnService) -> zbus::Result<()> {
    let mut streams = Vec::new();
    for rule in rules()? {
        streams.push(signals(connection, rule).await?);
    }
    let mut events = select_all(streams);
    let mut saved: Option<Vec<Saved>> = None;
    let mut read_saved_again = true;
    loop {
        // Before reading, so a notice after it is from the owner read.
        let nm = owner(connection).await;
        if read_saved_again || saved.is_none() {
            saved = read_saved(connection).await.ok();
        }
        let reading = match &saved {
            Some(s) => match read_active(connection, s).await {
                Ok(active) => Some(Reading {
                    saved: s.clone(),
                    active,
                }),
                Err(_) => None,
            },
            None => None,
        };
        if reading.is_none() {
            saved = None;
        }
        service.set_reading(reading).await;

        // Wait for a notice from NetworkManager (or the bus).
        read_saved_again = loop {
            let Some(message) = events.next().await else {
                return Ok(());
            };
            if let Some(again) = handle(service, &message, nm.as_deref()).await {
                break again;
            }
        };
        tokio::time::sleep(SETTLE).await;
        while let Some(Some(message)) = events.next().now_or_never() {
            read_saved_again |= handle(service, &message, nm.as_deref())
                .await
                .unwrap_or(false);
        }
    }
}

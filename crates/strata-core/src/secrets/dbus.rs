//! The agent on the system bus (#432): `org.freedesktop.NetworkManager.
//! SecretAgent` at [`PATH`], registered with NetworkManager's AgentManager.
//!
//! **Only NetworkManager is answered.** Any client on the bus can call the
//! object, so a call from anyone but the current owner of NetworkManager's
//! name is refused before it reaches the shell: otherwise a program could
//! put up a password prompt of its own choosing under strata's name.
//!
//! **Other agents** (nm-applet, GNOME Shell) are not fought: NetworkManager
//! keeps several per user and asks them in turn.
//!
//! **NetworkManager restarting** forgets every agent, so a new owner of its
//! name is registered with again, and the requests up end.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::message::Header;
use zbus::names::BusName;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

use super::{Agent, Outcome, Request, Status};

/// Where NetworkManager looks for an agent's object.
pub const PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";

const NM: &str = "org.freedesktop.NetworkManager";
const AGENT_MANAGER_PATH: &str = "/org/freedesktop/NetworkManager/AgentManager";
const AGENT_MANAGER: &str = "org.freedesktop.NetworkManager.AgentManager";

/// strata's name among NetworkManager's agents.
pub const IDENTIFIER: &str = "org.strata.core";

/// `NM_SECRET_AGENT_CAPABILITY_VPN_HINTS`: VPN requests come with hints.
const VPN_HINTS: u32 = 0x1;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.NetworkManager.SecretAgent")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    PermissionDenied(String),
    UserCanceled(String),
    NoSecrets(String),
}

pub type Settings = HashMap<String, HashMap<String, OwnedValue>>;

fn get<'a>(settings: &'a Settings, group: &str, key: &str) -> Option<&'a OwnedValue> {
    settings.get(group).and_then(|g| g.get(key))
}

fn string(settings: &Settings, group: &str, key: &str) -> String {
    get(settings, group, key)
        .and_then(|v| <&str>::try_from(&**v).ok())
        .unwrap_or_default()
        .to_owned()
}

/// The parts of a connection's settings the agent reads.
pub fn parse_connection(settings: &Settings) -> super::Connection {
    let ssid = get(settings, "802-11-wireless", "ssid")
        .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let eap = get(settings, "802-1x", "eap")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    let vpn_data = get(settings, "vpn", "data")
        .and_then(|v| HashMap::<String, String>::try_from(v.try_clone().ok()?).ok())
        .map(|m| m.into_iter().collect::<BTreeMap<_, _>>())
        .unwrap_or_default();
    let vpn_secrets = get(settings, "vpn", "secrets")
        .and_then(|v| HashMap::<String, String>::try_from(v.try_clone().ok()?).ok())
        .map(|m| m.into_iter().collect::<BTreeMap<_, _>>())
        .unwrap_or_default();
    super::Connection {
        id: string(settings, "connection", "id"),
        uuid: string(settings, "connection", "uuid"),
        kind: string(settings, "connection", "type"),
        ssid,
        key_mgmt: string(settings, "802-11-wireless-security", "key-mgmt"),
        auth_alg: string(settings, "802-11-wireless-security", "auth-alg"),
        wep_index: get(settings, "802-11-wireless-security", "wep-tx-keyidx")
            .and_then(|v| u32::try_from(&**v).ok())
            .unwrap_or(0),
        eap,
        vpn_service: string(settings, "vpn", "service-type"),
        vpn_data,
        vpn_secrets,
    }
}

/// NetworkManager's unique name on the bus, or None while it is not there.
async fn owner(connection: &Connection) -> Option<String> {
    let proxy = zbus::fdo::DBusProxy::new(connection).await.ok()?;
    let name = BusName::try_from(NM).ok()?;
    proxy.get_name_owner(name).await.ok().map(|n| n.to_string())
}

/// Whether the call in `header` is NetworkManager's.
async fn from_nm(connection: &Connection, header: &Header<'_>) -> bool {
    let Some(sender) = header.sender() else {
        return false;
    };
    owner(connection)
        .await
        .is_some_and(|nm| nm == sender.as_str())
}

fn denied() -> Error {
    Error::PermissionDenied("only NetworkManager may ask strata's agent".into())
}

/// A secret as a D-Bus string. The copy zvariant makes is not wiped.
fn value(text: &str) -> zbus::Result<OwnedValue> {
    Value::from(text).try_into().map_err(zbus::Error::from)
}

pub struct Interface(pub Arc<Agent>);

#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]
impl Interface {
    // NetworkManager's signature, plus the caller's header and the bus.
    #[allow(clippy::too_many_arguments)]
    async fn get_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        connection: Settings,
        connection_path: OwnedObjectPath,
        setting_name: String,
        hints: Vec<String>,
        flags: u32,
    ) -> Result<Settings, Error> {
        if !from_nm(bus, &header).await {
            return Err(denied());
        }
        let request = Request {
            connection: parse_connection(&connection),
            path: connection_path.to_string(),
            setting: setting_name,
            hints,
            flags,
        };
        match self.0.get_secrets(request).await {
            Outcome::Secrets {
                setting,
                values,
                vpn,
            } => {
                let mut group = HashMap::new();
                if vpn {
                    let dict: HashMap<&str, &str> = values
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    let dict: OwnedValue =
                        Value::from(dict).try_into().map_err(zbus::Error::from)?;
                    group.insert("secrets".to_owned(), dict);
                } else {
                    for (key, secret) in &values {
                        group.insert(key.clone(), value(secret.as_str())?);
                    }
                }
                Ok(HashMap::from([(setting, group)]))
            }
            Outcome::Cancelled => Err(Error::UserCanceled("the user cancelled".into())),
            Outcome::NoSecrets(why) => Err(Error::NoSecrets(why)),
        }
    }

    async fn cancel_get_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        connection_path: OwnedObjectPath,
        setting_name: String,
    ) -> Result<(), Error> {
        if !from_nm(bus, &header).await {
            return Err(denied());
        }
        self.0.cancel_for(connection_path.as_str(), &setting_name);
        Ok(())
    }

    /// NetworkManager keeps the secrets it is given: nothing to save.
    async fn save_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        _connection: Settings,
        _connection_path: OwnedObjectPath,
    ) -> Result<(), Error> {
        if !from_nm(bus, &header).await {
            return Err(denied());
        }
        Ok(())
    }

    /// strata keeps none: nothing to delete.
    async fn delete_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
        _connection: Settings,
        _connection_path: OwnedObjectPath,
    ) -> Result<(), Error> {
        if !from_nm(bus, &header).await {
            return Err(denied());
        }
        Ok(())
    }
}

async fn register(connection: &Connection) -> zbus::Result<()> {
    connection
        .call_method(
            Some(NM),
            AGENT_MANAGER_PATH,
            Some(AGENT_MANAGER),
            "RegisterWithCapabilities",
            &(IDENTIFIER, VPN_HINTS),
        )
        .await
        .map(|_| ())
}

async fn attempt(agent: &Agent, connection: &Connection) {
    match register(connection).await {
        Ok(()) => {
            tracing::info!("secrets: registered with NetworkManager as {IDENTIFIER}");
            agent.set_status(Status::Registered);
        }
        Err(err) => {
            tracing::warn!("secrets: cannot register with NetworkManager ({err})");
            agent.set_status(Status::Unavailable);
        }
    }
}

/// Serves the agent on the system bus and registers it with
/// NetworkManager, again whenever NetworkManager comes back. Runs for the
/// daemon's lifetime.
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
            tracing::warn!("secrets: no system bus ({err}); strata's secret agent is off");
            agent.set_status(Status::Unavailable);
            return;
        }
    };
    // Subscribed before registering, so a restart in between is not missed.
    let owners = match zbus::fdo::DBusProxy::new(&connection).await {
        Ok(proxy) => proxy
            .receive_name_owner_changed_with_args(&[(0, NM)])
            .await
            .ok(),
        Err(_) => None,
    };
    if owner(&connection).await.is_some() {
        attempt(&agent, &connection).await;
    } else {
        tracing::info!("secrets: NetworkManager is not running; waiting for it");
        agent.set_status(Status::Unavailable);
    }
    let Some(mut owners) = owners else {
        tracing::warn!(
            "secrets: cannot follow NetworkManager; a restart of it will not be noticed"
        );
        std::future::pending::<()>().await;
        return;
    };
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else {
            continue;
        };
        let ended = agent.cancel_all();
        if ended > 0 {
            tracing::info!("secrets: NetworkManager changed; {ended} request(s) ended");
        }
        if args.new_owner().is_some() {
            tracing::info!("secrets: NetworkManager started; registering again");
            attempt(&agent, &connection).await;
        } else {
            tracing::warn!("secrets: NetworkManager went away");
            agent.set_status(Status::Unavailable);
        }
    }
    tracing::warn!("secrets: lost the system bus; strata's secret agent is off");
    agent.set_status(Status::Unavailable);
    drop(connection);
}

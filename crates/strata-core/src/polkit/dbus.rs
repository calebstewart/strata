//! The agent on the system bus (#359): `org.freedesktop.PolicyKit1.
//! AuthenticationAgent` at [`PATH`], registered with polkitd's Authority
//! for the session.
//!
//! **The subject** is the session (`unix-session`), as polkit's own agents
//! register: logind's `auto` session (strata-core is a user service, in no
//! session itself, and for such a caller "auto" is the user's display
//! session, which is also the one polkitd finds for it). `XDG_SESSION_ID`
//! wins when set.
//!
//! **Another agent.** polkitd keeps one agent per session. If one is
//! registered already, strata-core logs it, names it when a scan of the
//! user's processes finds a known agent, publishes `agent: "taken"`, and
//! does not try again: polkitd says nothing when an agent leaves, so trying
//! again would mean polling it, and strata never replaces another agent.
//!
//! **polkitd restarting** (a NixOS switch that changes polkit) forgets
//! every agent, so a new owner of its name is registered with again.

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

use super::{Agent, Outcome, Request, Status};

/// Where the agent is served.
pub const PATH: &str = "/org/strata/PolkitAgent";

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";

/// Agents strata knows by their program's name, for the "taken" message.
const KNOWN_AGENTS: &[&str] = &[
    "hyprpolkitagent",
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
    "polkit-mate-authentication-agent-1",
    "lxpolkit",
    "lxqt-policykit-agent",
    "xfce-polkit",
    "polkit-efl-authentication-agent-1",
    "soteria",
];

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
}

/// A polkit identity: `(kind, details)`.
type Identity = (String, HashMap<String, OwnedValue>);

pub struct Interface(pub Arc<Agent>);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Interface {
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity>,
    ) -> Result<(), Error> {
        let uids = identities
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, d)| d.get("uid").and_then(|v| u32::try_from(v).ok()))
            .collect();
        let request = Request {
            action_id,
            message,
            icon_name,
            details,
            cookie,
            uids,
        };
        match self.0.authenticate(request).await {
            Outcome::Authenticated => Ok(()),
            Outcome::Cancelled => Err(Error::Cancelled(
                "Authentication dialog was dismissed by the user".into(),
            )),
            Outcome::Failed(why) => Err(Error::Failed(why)),
        }
    }

    async fn cancel_authentication(&self, cookie: String) -> Result<(), Error> {
        if self.0.cancel_cookie(&cookie) {
            Ok(())
        } else {
            Err(Error::Failed("no authentication with that cookie".into()))
        }
    }
}

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn register_authentication_agent(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        locale: &str,
        object_path: &str,
    ) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn get_session(&self, session_id: &str) -> zbus::Result<zbus::zvariant::OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
}

/// The session's id, as logind names it.
async fn session_id(connection: &Connection) -> zbus::Result<String> {
    let wanted = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "auto".into());
    let path = ManagerProxy::new(connection)
        .await?
        .get_session(&wanted)
        .await?;
    SessionProxy::builder(connection)
        .path(path)?
        .build()
        .await?
        .id()
        .await
}

/// What registering came to.
pub enum Registered {
    Yes,
    Taken,
    No(String),
}

/// Registers the agent at [`PATH`] for `session`.
pub async fn register(connection: &Connection, session: &str) -> Registered {
    let authority = match AuthorityProxy::new(connection).await {
        Ok(a) => a,
        Err(err) => return Registered::No(err.to_string()),
    };
    let subject = (
        "unix-session",
        HashMap::from([("session-id", Value::from(session))]),
    );
    let locale = std::env::var("LANG")
        .ok()
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| "C".into());
    match authority
        .register_authentication_agent(&subject, &locale, PATH)
        .await
    {
        Ok(()) => Registered::Yes,
        Err(zbus::Error::MethodError(_, Some(message), _))
            if message.contains("already exists") =>
        {
            Registered::Taken
        }
        Err(err) => Registered::No(err.to_string()),
    }
}

/// The first known agent among the user's processes.
pub fn other_agent() -> Option<String> {
    let me = rustix::process::getuid().as_raw();
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let owned = std::fs::metadata(entry.path())
            .map(|m| std::os::unix::fs::MetadataExt::uid(&m) == me)
            .unwrap_or(false);
        if !owned {
            continue;
        }
        let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            continue;
        };
        let argv0 = cmdline.split(|b| *b == 0).next().unwrap_or_default();
        let base = String::from_utf8_lossy(argv0);
        let base = base.rsplit('/').next().unwrap_or("");
        // Nix wraps programs as `.name-wrapped`.
        let base = base
            .strip_prefix('.')
            .and_then(|b| b.strip_suffix("-wrapped"))
            .unwrap_or(base);
        if let Some(known) = KNOWN_AGENTS.iter().find(|k| **k == base) {
            return Some((*known).to_owned());
        }
    }
    None
}

/// Serves the agent on the system bus and registers it for the session,
/// again whenever polkitd comes back. Runs for the daemon's lifetime.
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
            tracing::warn!("polkit: no system bus ({err}); strata's authentication agent is off");
            agent.set_status(Status::Unavailable);
            return;
        }
    };
    agent.attach_units(Arc::new(super::unit::Systemd(connection.clone())));
    let session = match session_id(&connection).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!(
                "polkit: cannot find the session in logind ({err}); strata's authentication agent is off"
            );
            agent.set_status(Status::Unavailable);
            return;
        }
    };
    // polkitd's owner changes: subscribed before registering, so a restart
    // in between is not missed.
    let owners = match zbus::fdo::DBusProxy::new(&connection).await {
        Ok(proxy) => proxy
            .receive_name_owner_changed_with_args(&[(0, AUTHORITY)])
            .await
            .ok(),
        Err(_) => None,
    };
    attempt(&agent, &connection, &session).await;
    let Some(mut owners) = owners else {
        // No way to follow polkitd: the registration holds as long as the
        // connection does, which is the daemon's lifetime (the object
        // server holds the connection only weakly, so dropping it here
        // would unregister the agent).
        tracing::warn!("polkit: cannot follow polkitd; a restart of it will not be noticed");
        std::future::pending::<()>().await;
        return;
    };
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else {
            continue;
        };
        // Whatever the change, the requests up are for a polkitd that is
        // gone: its cookies mean nothing to another.
        let ended = agent.cancel_all();
        if ended > 0 {
            tracing::info!("polkit: polkitd changed; {ended} request(s) ended");
        }
        if args.new_owner().is_some() {
            tracing::info!("polkit: polkitd started; registering again");
            attempt(&agent, &connection, &session).await;
        } else {
            tracing::warn!("polkit: polkitd went away");
            agent.set_status(Status::Unavailable);
        }
    }
    // The bus connection ended under the stream.
    tracing::warn!("polkit: lost the system bus; strata's authentication agent is off");
    agent.set_status(Status::Unavailable);
    drop(connection);
}

async fn attempt(agent: &Agent, connection: &Connection, session: &str) {
    match register(connection, session).await {
        Registered::Yes => {
            tracing::info!("polkit: authentication agent registered for session {session}");
            agent.set_status(Status::Registered);
        }
        Registered::Taken => {
            let other = other_agent();
            let named = other
                .as_deref()
                .map(|o| format!(" ({o})"))
                .unwrap_or_default();
            tracing::warn!(
                "polkit: another authentication agent{named} is registered for session {session}; \
                 strata's prompt is off. Disable the other agent and restart strata-core."
            );
            agent.set_status(Status::Taken(other));
        }
        Registered::No(err) => {
            tracing::warn!(
                "polkit: cannot register the authentication agent ({err}); is polkit enabled?"
            );
            agent.set_status(Status::Unavailable);
        }
    }
}

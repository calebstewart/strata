//! What a systemd unit request is about: the card's unit box.
//!
//! When something asks polkit to start, stop or restart a unit
//! (`systemctl restart`, run0), systemd passes polkitd only the unit's
//! name and the verb (the `unit` and `verb` details of
//! [`ACTION`]). For a unit systemd has, strata-core asks it for the
//! unit's `Description` ([`Units`]), bounded by [`LOOKUP_TIMEOUT`] so the
//! card is never held back; the box fills in when the answer comes.
//!
//! **A transient unit** (run0, systemd-run, any `StartTransientUnit`)
//! does not exist while the card is up: systemd asks polkit before it
//! reads the unit's properties, and creates the unit only once polkit
//! says yes. Nothing about what it will run is known, so it is not looked
//! up, and the card says so. run0's own command line is not shown either:
//! the unit's name points at the run0 process, but a process can send the
//! call under such a name and then exec the real run0 with other
//! arguments, so its argv proves nothing (#363 is about systemd passing
//! the command to polkit itself).

use std::collections::HashMap;
use std::time::Duration;

use serde::Serialize;
use zbus::Connection;

use super::helper::BoxFuture;

/// The polkit action systemd asks for unit jobs.
pub const ACTION: &str = "org.freedesktop.systemd1.manage-units";

/// How long the card's box waits for systemd's answer.
pub const LOOKUP_TIMEOUT: Duration = Duration::from_millis(500);

/// The unit a request is about, the view's `unit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unit {
    pub name: String,
    pub verb: String,
    /// systemd's `Description`, or "" (not known yet, not found, a
    /// transient unit).
    pub description: String,
    /// A new transient unit: there is nothing to look up.
    pub transient: bool,
}

impl Unit {
    /// The unit a request with these details is about, if it is a unit
    /// job.
    pub fn from_request(action_id: &str, details: &HashMap<String, String>) -> Option<Self> {
        if action_id != ACTION {
            return None;
        }
        let name = details.get("unit").filter(|n| !n.is_empty())?;
        // systemd's untranslated message for StartTransientUnit is
        // "Authentication is required to start transient unit '$(unit)'."
        let transient = details
            .get("polkit.message")
            .is_some_and(|m| m.contains("transient unit"));
        Some(Self {
            name: name.clone(),
            verb: details.get("verb").cloned().unwrap_or_default(),
            description: String::new(),
            transient,
        })
    }
}

/// Asks systemd about units.
pub trait Units: Send + Sync {
    /// Unit `name`'s description; None when systemd has no such unit.
    fn description<'a>(&'a self, name: &'a str) -> BoxFuture<'a, zbus::Result<Option<String>>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn load_unit(&self, name: &str) -> zbus::Result<zbus::zvariant::OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1"
)]
trait SystemdUnit {
    #[zbus(property)]
    fn load_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn description(&self) -> zbus::Result<String>;
}

/// The system manager, on the agent's system-bus connection.
///
/// `LoadUnit` is what `systemctl status` calls: it needs no privilege,
/// and a unit not loaded yet is loaded and collected again later.
/// systemd's polkit check does not block its bus, so asking it while it
/// waits on the card is fine.
pub struct Systemd(pub Connection);

impl Units for Systemd {
    fn description<'a>(&'a self, name: &'a str) -> BoxFuture<'a, zbus::Result<Option<String>>> {
        Box::pin(async move {
            let manager = ManagerProxy::new(&self.0).await?;
            let path = manager.load_unit(name).await?;
            let unit = SystemdUnitProxy::builder(&self.0)
                .path(path)?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await?;
            if unit.load_state().await? == "not-found" {
                return Ok(None);
            }
            // A unit with no Description reads as its name: nothing to add.
            let description = unit.description().await?;
            Ok(Some(if description == name {
                String::new()
            } else {
                description
            }))
        })
    }
}

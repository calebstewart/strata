//! The session bus side: `org.freedesktop.ScreenSaver` for apps, and the
//! chain's state for strata-core (`art.calebstew.Strata.Idle`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use crate::logind::Logind;
use crate::policy::Shown;
use crate::screensaver::{self, Holders, InhibitError};

/// The chain's state: its well-known name, path and interface.
pub const IDLE_NAME: &str = "art.calebstew.Strata.Idle";
pub const IDLE_PATH: &str = "/art/calebstew/Strata/Idle";
pub const SCREENSAVER_NAME: &str = "org.freedesktop.ScreenSaver";
/// Apps call either.
pub const SCREENSAVER_PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];

/// The chain as configured and as it is now. Read-only: strata-core reads
/// it for the keep-awake tile.
pub struct IdleState {
    pub lock_after: u32,
    pub screen_off_after: u32,
    pub suspend_after: u32,
    pub shown: Shown,
}

#[zbus::interface(name = "art.calebstew.Strata.Idle")]
impl IdleState {
    /// Seconds idle before the session locks; 0 for never.
    #[zbus(property)]
    fn lock_after(&self) -> u32 {
        self.lock_after
    }

    /// Seconds idle before the screens turn off; 0 for never.
    #[zbus(property)]
    fn screen_off_after(&self) -> u32 {
        self.screen_off_after
    }

    /// Seconds idle before the machine suspends; 0 for never.
    #[zbus(property)]
    fn suspend_after(&self) -> u32 {
        self.suspend_after
    }

    /// "" while there is activity; else the last step run in this idle
    /// stretch: "lock", "screens-off" or "suspend".
    #[zbus(property)]
    fn step(&self) -> String {
        self.shown.step.clone()
    }

    /// Suspend's time came, but logind blocks it: it runs once nothing does.
    #[zbus(property)]
    fn suspend_waiting(&self) -> bool {
        self.shown.suspend_waiting
    }

    /// What logind blocks now, of "idle" and "sleep".
    #[zbus(property)]
    fn blocked(&self) -> Vec<String> {
        self.shown.blocked.clone()
    }
}

pub struct ScreenSaver {
    pub holders: Arc<Holders>,
    pub logind: Logind,
    pub locked: Arc<AtomicBool>,
    pub activity: mpsc::UnboundedSender<()>,
}

/// The app id of the caller's systemd scope, if it has one.
async fn scope_app(connection: &zbus::Connection, sender: &str) -> Option<String> {
    let dbus = zbus::fdo::DBusProxy::new(connection).await.ok()?;
    let name = zbus::names::BusName::try_from(sender).ok()?;
    let pid = dbus.get_connection_unix_process_id(name).await.ok()?;
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    screensaver::scope_app_id(&cgroup)
}

/// Whether `owner` (a unique name, which the bus never reuses) is still
/// connected. Taken as yes if the bus cannot say, so a hiccup never drops a
/// holder whose app is there.
async fn still_on_bus(connection: &zbus::Connection, owner: &str) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(connection).await else {
        return true;
    };
    let Ok(name) = zbus::names::BusName::try_from(owner) else {
        return true;
    };
    dbus.name_has_owner(name).await.unwrap_or(true)
}

fn sender(header: &Header<'_>) -> zbus::fdo::Result<String> {
    header
        .sender()
        .map(|s| s.to_string())
        .ok_or_else(|| zbus::fdo::Error::AccessDenied("no sender".into()))
}

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaver {
    /// Holds idle off for the caller until `UnInhibit` or until it leaves
    /// the bus.
    async fn inhibit(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
        application_name: String,
        reason_for_inhibit: String,
    ) -> zbus::fdo::Result<u32> {
        let owner = sender(&header)?;
        let who = screensaver::who(scope_app(connection, &owner).await, &application_name);
        let why = screensaver::why(&reason_for_inhibit);
        match self.holders.inhibit(&owner, &who, &why).await {
            Ok(cookie) => {
                // A caller that left while this call waited on the bus or
                // logind: its NameOwnerChanged found nothing to let go, so
                // it is let go here. Gone later, NameOwnerChanged finds it.
                if !still_on_bus(connection, &owner).await {
                    self.holders.left(&owner).await;
                }
                Ok(cookie)
            }
            Err(InhibitError::Limit(msg)) => Err(zbus::fdo::Error::LimitsExceeded(msg)),
            Err(InhibitError::Refused(msg)) => Err(zbus::fdo::Error::Failed(format!(
                "logind refused the inhibitor: {msg}"
            ))),
        }
    }

    async fn un_inhibit(
        &self,
        #[zbus(header)] header: Header<'_>,
        cookie: u32,
    ) -> zbus::fdo::Result<()> {
        let owner = sender(&header)?;
        self.holders.uninhibit(&owner, cookie).await;
        Ok(())
    }

    /// Whether the session is locked (logind's `LockedHint`).
    fn get_active(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    /// Locks the session, as `loginctl lock-session` does.
    async fn lock(&self) -> zbus::fdo::Result<()> {
        self.logind
            .session
            .lock()
            .await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    /// As if there were input: the idle count starts over, and screens
    /// idling turned off come back on. It unlocks nothing, and does nothing
    /// while locked: an app's holders are let go behind the lock, and a
    /// player's heartbeat must not keep the screens lit and the machine up
    /// there with no holder on the tile.
    fn simulate_user_activity(&self) {
        if self.locked.load(Ordering::SeqCst) {
            return;
        }
        let _ = self.activity.send(());
    }

    /// Not tracked.
    fn get_active_time(&self) -> u32 {
        0
    }

    /// Not tracked.
    fn get_session_idle_time(&self) -> u32 {
        0
    }

    #[zbus(signal)]
    pub async fn active_changed(emitter: &SignalEmitter<'_>, new_value: bool) -> zbus::Result<()>;
}

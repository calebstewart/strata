//! logind on the system bus: the session's lock state and inhibitors.
//!
//! The lock screen (strata-lockd) mirrors its state in logind's
//! `LockedHint`, so the daemon only has to watch that property: the
//! notification router hides toasts while locked, and keep awake (`awake`)
//! lets the screens go off. Keep awake also takes its idle inhibitor here.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use futures_util::StreamExt;
use tokio::sync::OnceCell;
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn get_session(&self, session_id: &str) -> zbus::Result<OwnedObjectPath>;

    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    fn suspend(&self, interactive: bool) -> zbus::Result<()>;

    fn hibernate(&self, interactive: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
}

/// Told the lock state: once at the start, then on every change.
pub type LockSink = Box<dyn Fn(bool) + Send + Sync>;

/// Follows the session's `LockedHint` for the daemon's lifetime. The
/// session is `XDG_SESSION_ID` if set, else logind's "auto": strata-core is
/// a user service, not in a session itself, and for such callers "auto" is
/// the user's display session (as strata-lockd resolves it). Without logind
/// the sinks are never told, and the session counts as unlocked.
pub async fn watch(sinks: Vec<LockSink>) {
    if let Err(err) = follow(&sinks).await {
        tracing::warn!(
            "cannot follow the lock state ({err}); toasts show even while locked, \
             and keep awake keeps the screens on while locked"
        );
    }
}

async fn follow(sinks: &[LockSink]) -> zbus::Result<()> {
    let session_id = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".into());
    let connection = zbus::Connection::system().await?;
    let path = ManagerProxy::new(&connection)
        .await?
        .get_session(&session_id)
        .await?;
    let session = SessionProxy::builder(&connection)
        .path(path)?
        .build()
        .await?;
    let tell = |locked: bool| sinks.iter().for_each(|sink| sink(locked));
    // Subscribe before reading, so a change in between is not lost.
    let mut changes = session.receive_locked_hint_changed().await;
    tell(session.locked_hint().await?);
    while let Some(change) = changes.next().await {
        match change.get().await {
            Ok(locked) => tell(locked),
            Err(err) => tracing::warn!("unreadable LockedHint: {err}"),
        }
    }
    Ok(())
}

/// What an inhibitor is held by: dropping it releases the inhibitor.
pub type Held = Box<dyn Send + Sync>;

/// Takes logind `idle` block inhibitors (keep awake). hypridle honours them
/// (`ignore_systemd_inhibit = false`): it watches the manager's
/// `BlockInhibited` for `idle`. The inhibitor is a file descriptor, so it is
/// released when the daemon exits however it exits.
#[derive(Default)]
pub struct IdleInhibitor {
    manager: OnceCell<ManagerProxy<'static>>,
}

impl crate::awake::Inhibitor for IdleInhibitor {
    fn take(&self) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>> {
        Box::pin(async move {
            let manager = self
                .manager
                .get_or_try_init(|| async {
                    let connection = zbus::Connection::system().await?;
                    ManagerProxy::new(&connection).await
                })
                .await
                .map_err(|e| e.to_string())?;
            let fd = manager
                .inhibit("idle", "strata", "Keep awake", "block")
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(fd) as Held)
        })
    }
}

/// Remote control as a lock sink: the phone bridge posts at once while the
/// session is locked, and waits a little while you are at the desk.
pub fn remote(agents: Arc<crate::agents::AgentService>) -> LockSink {
    Box::new(move |locked| agents.set_desk_locked(locked))
}

/// The notification router as a lock sink.
pub fn notifications(router: Arc<crate::notifications::Notifications>) -> LockSink {
    Box::new(move |locked| router.set_locked(locked))
}

/// Suspends or hibernates the machine (the battery's critical action).
/// Failures are logged: there is no one to tell.
pub async fn sleep(action: crate::config::CriticalAction) {
    use crate::config::CriticalAction;
    let result = async {
        let connection = zbus::Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        match action {
            CriticalAction::None => Ok(()),
            CriticalAction::Suspend => manager.suspend(false).await,
            CriticalAction::Hibernate => manager.hibernate(false).await,
        }
    }
    .await;
    if let Err(err) = result {
        tracing::warn!("cannot {action:?} on a critical battery: {err}");
    }
}

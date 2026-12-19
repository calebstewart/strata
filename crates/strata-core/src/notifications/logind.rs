//! Toast suppression while locked: the lock screen (strata-lockd) mirrors
//! its state in logind's `LockedHint`, so the daemon only has to watch that
//! property on the system bus.

use std::sync::Arc;

use futures_util::StreamExt;

use super::Notifications;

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
    fn locked_hint(&self) -> zbus::Result<bool>;
}

/// Follows the session's `LockedHint` for the daemon's lifetime. The
/// session is `XDG_SESSION_ID` if set, else logind's "auto": strata-core is
/// a user service, not in a session itself, and for such callers "auto" is
/// the user's display session (as strata-lockd resolves it). Without logind
/// toasts are never suppressed.
pub async fn watch(router: Arc<Notifications>) {
    if let Err(err) = follow(&router).await {
        tracing::warn!(
            "notifications: cannot follow the lock state ({err}); toasts show even while locked"
        );
    }
}

async fn follow(router: &Arc<Notifications>) -> zbus::Result<()> {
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
    // Subscribe before reading, so a change in between is not lost.
    let mut changes = session.receive_locked_hint_changed().await;
    router.set_locked(session.locked_hint().await?);
    while let Some(change) = changes.next().await {
        match change.get().await {
            Ok(locked) => router.set_locked(locked),
            Err(err) => tracing::warn!("notifications: unreadable LockedHint: {err}"),
        }
    }
    Ok(())
}

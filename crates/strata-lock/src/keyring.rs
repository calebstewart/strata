//! The login keyring, through the Secret Service API on the session bus.
//!
//! A fingerprint gives PAM no secret, so it cannot unlock a locked keyring:
//! unlocking that way leaves every app that reads a secret prompting for the
//! password. So while the session is locked, the lock screen is told whether
//! the default keyring is locked, and while it is, it accepts only the
//! password (which pam_gnome_keyring then uses to unlock the keyring).
//!
//! The lock screen starts every lock password-only and waits to hear
//! otherwise, so an unreachable keyring or a slow check can only ever cost
//! the fingerprint, never let it through ahead of a locked keyring.

use std::time::Duration;

use tokio::sync::watch;
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedObjectPath;

use crate::ui::Quickshell;

/// How often the keyring is checked while the session stays locked. It can
/// lock behind our back (`gnome-keyring` timeouts, Seahorse, `secret-tool
/// lock`); the check is one D-Bus round trip.
const POLL: Duration = Duration::from_secs(2);

#[zbus::proxy(
    interface = "org.freedesktop.Secret.Service",
    default_service = "org.freedesktop.secrets",
    default_path = "/org/freedesktop/secrets"
)]
trait Service {
    fn read_alias(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.Secret.Collection",
    default_service = "org.freedesktop.secrets"
)]
trait Collection {
    #[zbus(property)]
    fn locked(&self) -> zbus::Result<bool>;
}

/// The lock screen as the keyring follower needs it: whether it is locked,
/// and which lock this is. `lock` changes every time the screen goes from
/// unlocked to locked, so a lock that follows an unlock too closely for the
/// follower to see the unlock still gets a fresh answer (the lock screen
/// forgets the last one at every lock).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LockView {
    pub locked: bool,
    pub lock: u64,
}

/// Whether the default keyring is locked. No default keyring means nothing
/// to unlock, so not locked.
async fn default_keyring_locked(connection: &zbus::Connection) -> zbus::Result<bool> {
    let path = ServiceProxy::new(connection)
        .await?
        .read_alias("default")
        .await?;
    if path.as_str() == "/" {
        return Ok(false);
    }
    // Uncached: every check reads the property afresh.
    CollectionProxy::builder(connection)
        .path(path)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .locked()
        .await
}

async fn check(connection: &mut Option<zbus::Connection>) -> zbus::Result<bool> {
    let conn = match connection {
        Some(conn) => conn,
        None => connection.insert(zbus::Connection::session().await?),
    };
    default_keyring_locked(conn).await
}

/// Keeps the lock screen's password requirement in line with the keyring
/// for as long as the daemon runs. Returns when the sender is gone.
pub async fn follow(quickshell: Quickshell, mut view: watch::Receiver<LockView>) {
    let mut connection = None;
    // What the lock screen was told during the current lock.
    let mut told: Option<(u64, bool)> = None;
    let mut failing = false;

    loop {
        let current = *view.borrow_and_update();
        if current.locked {
            match check(&mut connection).await {
                Ok(required) => {
                    failing = false;
                    if told != Some((current.lock, required)) {
                        match quickshell.set_password_required(required).await {
                            Ok(_) => told = Some((current.lock, required)),
                            // Retried at the next poll.
                            Err(e) => eprintln!(
                                "strata-lockd: cannot tell the lock screen about the keyring: {e}"
                            ),
                        }
                    }
                }
                Err(e) => {
                    connection = None;
                    if !failing {
                        eprintln!(
                            "strata-lockd: cannot read the login keyring's state ({e}); \
                             the lock screen keeps asking for a password"
                        );
                        failing = true;
                    }
                }
            }
            tokio::select! {
                changed = view.changed() => if changed.is_err() { return },
                _ = tokio::time::sleep(POLL) => {}
            }
        } else if view.changed().await.is_err() {
            return;
        }
    }
}

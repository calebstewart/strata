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
//!
//! With `--keyring-lock-on-sleep` the daemon also locks the keyring before
//! every sleep ([`lock_default`]). gnome-keyring has no such lock of its own,
//! and the Secret Service `Lock` call needs no prompt.

use std::time::Duration;

use std::sync::Arc;

use tokio::sync::{watch, Mutex};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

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

    fn lock(
        &self,
        objects: &[&ObjectPath<'_>],
    ) -> zbus::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)>;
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
/// forgets the last one at every lock). `keyring_locks` counts the times the
/// daemon locked the keyring itself, so the follower answers afresh then
/// too, and drops a check that was in flight across it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LockView {
    pub locked: bool,
    pub lock: u64,
    pub keyring_locks: u64,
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

async fn session(connection: &mut Option<zbus::Connection>) -> zbus::Result<&zbus::Connection> {
    Ok(match connection {
        Some(conn) => conn,
        None => connection.insert(zbus::Connection::session().await?),
    })
}

async fn check(connection: &mut Option<zbus::Connection>) -> zbus::Result<bool> {
    default_keyring_locked(session(connection).await?).await
}

/// Locks the default keyring. Returns whether there was one to lock. A
/// failed call drops the connection, so the next one starts afresh.
pub async fn lock_default(connection: &mut Option<zbus::Connection>) -> zbus::Result<bool> {
    let result = async {
        let service = ServiceProxy::new(session(connection).await?).await?;
        let path = service.read_alias("default").await?;
        if path.as_str() == "/" {
            return Ok(false);
        }
        // Locking never prompts in gnome-keyring; a prompt path other than
        // "/" would be a provider asking to confirm, which is not run here.
        let (_, prompt) = service.lock(&[&path]).await?;
        if prompt.as_str() != "/" {
            return Err(zbus::Error::Failure(format!(
                "the keyring asked for a prompt ({}) to lock",
                prompt.as_str()
            )));
        }
        Ok(true)
    }
    .await;
    if result.is_err() {
        *connection = None;
    }
    result
}

/// Keeps the lock screen's password requirement in line with the keyring
/// for as long as the daemon runs. Returns when the sender is gone.
///
/// `telling` serialises telling the lock screen with the daemon, which tells
/// it too after its own [`lock_default`] on sleep.
pub async fn follow(
    quickshell: Quickshell,
    mut view: watch::Receiver<LockView>,
    telling: Arc<Mutex<()>>,
) {
    let mut connection = None;
    // What the lock screen was told, for which lock and keyring lock.
    let mut told: Option<((u64, u64), bool)> = None;
    let mut failing = false;

    loop {
        let current = *view.borrow_and_update();
        if current.locked {
            let key = (current.lock, current.keyring_locks);
            // Held from the check to the lock screen's answer, as the daemon
            // holds it to tell the lock screen after locking the keyring: an
            // answer read before that lock cannot land after the daemon's.
            let telling = telling.lock().await;
            match check(&mut connection).await {
                Ok(required) => {
                    failing = false;
                    if told != Some((key, required)) {
                        match quickshell.set_password_required(required).await {
                            Ok(_) => told = Some((key, required)),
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
            drop(telling);
            tokio::select! {
                changed = view.changed() => if changed.is_err() { return },
                _ = tokio::time::sleep(POLL) => {}
            }
        } else if view.changed().await.is_err() {
            return;
        }
    }
}

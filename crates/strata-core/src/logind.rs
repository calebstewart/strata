//! logind on the system bus: the session's lock state and inhibitors.
//!
//! The lock screen (strata-lockd) mirrors its state in logind's
//! `LockedHint`, so the daemon only has to watch that property: the
//! notification router hides toasts while locked, and keep awake (`awake`)
//! lets the screens go off. Keep awake takes its inhibitors here, and
//! the portal's Inhibit (`inhibit`) its apps' idle, sleep and shutdown ones.
//! Notification sounds ask about the lid ([`Lid`]), and the plug sounds
//! hear when the machine sleeps and wakes ([`watch_sleep`]).

use std::future::Future;
use std::os::fd::{AsFd, BorrowedFd};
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

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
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

/// Something an inhibitor is held by: dropping it releases the inhibitor.
/// A real one is logind's file descriptor, which `fd` lends so systemd's
/// file descriptor store can keep it across a restart (`fdstore`).
pub trait Hold: Send + Sync {
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }
}

impl Hold for std::os::fd::OwnedFd {
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(self.as_fd())
    }
}

/// What an inhibitor is held by.
pub type Held = Box<dyn Hold>;

/// Takes logind block inhibitors. The inhibitor is a file descriptor, so it
/// is released when the daemon exits however it exits (unless systemd's
/// store keeps a copy, see `fdstore`).
#[derive(Default)]
pub struct Inhibitors {
    manager: OnceCell<ManagerProxy<'static>>,
}

impl Inhibitors {
    /// A block inhibitor for `what` (`idle`, `sleep`, `shutdown`), shown in
    /// `systemd-inhibit --list` as held by `who` for `why`.
    pub async fn take(&self, what: &str, who: &str, why: &str) -> Result<Held, String> {
        let manager = self
            .manager
            .get_or_try_init(|| async {
                let connection = zbus::Connection::system().await?;
                ManagerProxy::new(&connection).await
            })
            .await
            .map_err(|e| e.to_string())?;
        let fd = manager
            .inhibit(what, who, why, "block")
            .await
            .map_err(|e| e.to_string())?;
        Ok(Box::new(std::os::fd::OwnedFd::from(fd)) as Held)
    }
}

/// Takes keep awake's logind block inhibitors: `idle` while unlocked,
/// `sleep` while locked. strata-idled honours them: it watches the
/// manager's `BlockInhibited`.
#[derive(Default)]
pub struct AwakeInhibitor {
    inhibitors: Inhibitors,
}

impl crate::awake::Inhibitor for AwakeInhibitor {
    fn take(
        &self,
        kind: crate::awake::Kind,
    ) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + '_>> {
        Box::pin(self.inhibitors.take(kind.as_str(), "strata", "Keep awake"))
    }
}

impl crate::portal::inhibit::Logind for Inhibitors {
    fn take<'a>(
        &'a self,
        what: crate::portal::inhibit::Kind,
        who: &'a str,
        why: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Held, String>> + Send + 'a>> {
        Box::pin(Inhibitors::take(self, what.as_str(), who, why))
    }
}

/// Remote control as a lock sink: the phone bridge posts at once while the
/// session is locked, and waits a little while you are at the desk.
pub fn remote(agents: Arc<crate::agents::AgentService>) -> LockSink {
    Box::new(move |locked| agents.set_desk_locked(locked))
}

/// Calls `sink` each time logind says the machine is about to sleep and
/// each time it woke (`PrepareForSleep`, both ways), for the daemon's
/// lifetime. Without logind it is never called.
pub async fn watch_sleep(sink: impl Fn() + Send) {
    let result = async {
        let connection = zbus::Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        let mut sleeps = manager.receive_prepare_for_sleep().await?;
        while let Some(signal) = sleeps.next().await {
            match signal.args() {
                Ok(args) => {
                    tracing::debug!("logind: PrepareForSleep({})", args.start);
                    sink();
                }
                Err(err) => tracing::warn!("unreadable PrepareForSleep: {err}"),
            }
        }
        Ok::<_, zbus::Error>(())
    }
    .await;
    if let Err(err) = result {
        tracing::warn!("cannot follow sleep ({err}); plugging in while asleep may sound on waking");
    }
}

/// The notification router as a lock sink.
pub fn notifications(router: Arc<crate::notifications::Notifications>) -> LockSink {
    Box::new(move |locked| router.set_locked(locked))
}

/// The lid, for notification sounds: logind's `LidClosed` (which signals
/// its changes) and `Docked` (which does not, so it is read when needed).
#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait LidManager {
    #[zbus(property)]
    fn lid_closed(&self) -> zbus::Result<bool>;

    #[zbus(property(emits_changed_signal = "false"))]
    fn docked(&self) -> zbus::Result<bool>;
}

/// Whether anyone is likely at the machine, as notification sounds ask
/// ([`crate::notifications::sound::Away`]): away while the lid is shut
/// and nothing is docked (no external display or dock). Without logind,
/// never away.
#[derive(Default)]
pub struct Lid {
    manager: OnceCell<Option<LidManagerProxy<'static>>>,
}

impl Lid {
    async fn manager(&self) -> Option<&LidManagerProxy<'static>> {
        self.manager
            .get_or_init(|| async {
                let proxy = async {
                    let connection = zbus::Connection::system().await?;
                    LidManagerProxy::new(&connection).await
                };
                match proxy.await {
                    Ok(p) => Some(p),
                    Err(err) => {
                        tracing::warn!(
                            "cannot read the lid from logind ({err}); \
                             notification sounds play with the lid shut"
                        );
                        None
                    }
                }
            })
            .await
            .as_ref()
    }

    /// The lid is shut and nothing is docked. `LidClosed` comes from the
    /// proxy's cache, which its change signal keeps current; `Docked` is
    /// read from logind only then.
    pub async fn away(&self) -> bool {
        let Some(m) = self.manager().await else {
            return false;
        };
        if !m.lid_closed().await.unwrap_or(false) {
            return false;
        }
        !m.docked().await.unwrap_or(true)
    }

    pub fn into_away(self: Arc<Self>) -> crate::notifications::sound::Away {
        Arc::new(move || {
            let lid = self.clone();
            Box::pin(async move { lid.away().await })
        })
    }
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

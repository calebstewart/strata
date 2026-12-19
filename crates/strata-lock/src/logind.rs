//! logind on the system bus: the session's `Lock`/`Unlock` signals, the
//! manager's `PrepareForSleep`, the sleep delay inhibitor and `LockedHint`.

use futures_util::StreamExt;
use tokio::sync::mpsc::UnboundedSender;
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

use crate::machine::Event;

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn get_session(&self, session_id: &str) -> zbus::Result<OwnedObjectPath>;

    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    fn set_locked_hint(&self, locked: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;

    #[zbus(signal)]
    fn lock(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn unlock(&self) -> zbus::Result<()>;
}

pub struct Logind {
    manager: ManagerProxy<'static>,
    session: SessionProxy<'static>,
}

impl Logind {
    /// Connects to logind and finds the session to watch: `XDG_SESSION_ID`
    /// when the environment has it, otherwise logind's "auto" session. A user
    /// service is not itself in a session, and for such callers "auto" means
    /// the user's display session, which is the graphical one we lock.
    pub async fn connect(session_id: Option<&str>) -> zbus::Result<Self> {
        let connection = zbus::Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        let path = manager.get_session(session_id.unwrap_or("auto")).await?;
        let session = SessionProxy::builder(&connection)
            .path(path)?
            .build()
            .await?;
        Ok(Self { manager, session })
    }

    pub fn session_path(&self) -> String {
        self.session.inner().path().to_string()
    }

    pub async fn locked_hint(&self) -> zbus::Result<bool> {
        self.session.locked_hint().await
    }

    pub async fn set_locked_hint(&self, locked: bool) -> zbus::Result<()> {
        self.session.set_locked_hint(locked).await
    }

    /// Takes a sleep delay inhibitor. logind waits (up to its
    /// `InhibitDelayMaxSec`) for it to be closed before suspending; dropping
    /// the returned fd releases it.
    pub async fn inhibit_sleep(&self) -> zbus::Result<OwnedFd> {
        self.manager
            .inhibit(
                "sleep",
                "strata",
                "Lock the screen before the machine sleeps",
                "delay",
            )
            .await
    }

    /// Forwards logind's signals as events until the bus connection ends,
    /// which the caller treats as fatal (systemd restarts the daemon, and the
    /// restarted daemon picks the lock state back up from `LockedHint`).
    pub async fn forward(&self, events: UnboundedSender<Event>) -> zbus::Result<()> {
        let mut lock = self.session.receive_lock().await?;
        let mut unlock = self.session.receive_unlock().await?;
        let mut sleep = self.manager.receive_prepare_for_sleep().await?;

        loop {
            let event = tokio::select! {
                signal = lock.next() => signal.map(|_| Event::LockRequested),
                signal = unlock.next() => signal.map(|_| Event::UnlockRequested),
                signal = sleep.next() => match signal {
                    Some(signal) => Some(if signal.args()?.start {
                        Event::PrepareForSleep
                    } else {
                        Event::Resumed
                    }),
                    None => None,
                },
            };
            let Some(event) = event else {
                return Err(zbus::Error::Failure(
                    "logind signal stream ended".to_string(),
                ));
            };
            if events.send(event).is_err() {
                return Ok(());
            }
        }
    }
}

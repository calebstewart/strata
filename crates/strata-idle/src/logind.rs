//! logind on the system bus: the manager's `BlockInhibited`,
//! `PrepareForSleep` and `Inhibit`, and the session's `LockedHint` and
//! `Lock`.

use std::future::Future;
use std::os::fd::OwnedFd;
use std::pin::Pin;

use zbus::zvariant::OwnedObjectPath;

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
pub trait Manager {
    fn get_session(&self, session_id: &str) -> zbus::Result<OwnedObjectPath>;

    fn inhibit(
        &self,
        what: &str,
        who: &str,
        why: &str,
        mode: &str,
    ) -> zbus::Result<zbus::zvariant::OwnedFd>;

    #[zbus(property)]
    fn block_inhibited(&self) -> zbus::Result<String>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
pub trait Session {
    fn lock(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
}

#[derive(Clone)]
pub struct Logind {
    pub manager: ManagerProxy<'static>,
    pub session: SessionProxy<'static>,
}

impl Logind {
    /// `XDG_SESSION_ID`, else logind's "auto" session: for a user service,
    /// the user's display session.
    pub async fn connect() -> zbus::Result<Self> {
        let id = std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "auto".into());
        let connection = zbus::Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        let path = manager.get_session(&id).await?;
        let session = SessionProxy::builder(&connection)
            .path(path)?
            .build()
            .await?;
        Ok(Self { manager, session })
    }
}

/// Takes a logind `idle` block inhibitor (logind's in the daemon, a fake in
/// tests).
pub trait Inhibitor: Send + Sync {
    fn take<'a>(
        &'a self,
        who: &'a str,
        why: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<OwnedFd, String>> + Send + 'a>>;
}

impl Inhibitor for ManagerProxy<'static> {
    fn take<'a>(
        &'a self,
        who: &'a str,
        why: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<OwnedFd, String>> + Send + 'a>> {
        Box::pin(async move {
            let fd = self
                .inhibit("idle", who, why, "block")
                .await
                .map_err(|e| e.to_string())?;
            Ok(OwnedFd::from(fd))
        })
    }
}

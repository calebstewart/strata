//! The user's systemd manager on the session bus: just enough to start the
//! unit that waits for the first unlock.

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<zbus::zvariant::OwnedObjectPath>;
}

/// Queues a start of `unit` (as `systemctl --user start --no-block` would)
/// and returns once systemd accepted the job. Starting an active unit does
/// nothing.
pub async fn start_unit(unit: &str) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    ManagerProxy::new(&connection)
        .await?
        .start_unit(unit, "replace")
        .await?;
    Ok(())
}

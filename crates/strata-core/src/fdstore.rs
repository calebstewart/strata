//! systemd's file descriptor store: inhibitors that outlive a restart.
//!
//! A home-manager switch restarts strata-core, and so does a crash
//! (`Restart=on-failure`). The logind inhibitors it holds (keep awake's,
//! and the ones it holds for apps through the portal) are file
//! descriptors, so a restart would let them go. Each is also handed to
//! systemd (`sd_notify` `FDSTORE=1` with `FDNAME=<name>`), which keeps a copy
//! open while the unit restarts (`FileDescriptorStorePreserve=restart`,
//! nix/hm/services.nix) and passes them back to the next strata-core
//! (`LISTEN_FDS`, `LISTEN_FDNAMES`). logind never sees the inhibitor go.
//!
//! What each fd stands for is kept beside it, in files under
//! `$XDG_RUNTIME_DIR/strata` (`awake`, `inhibit`). A stopped unit, or
//! logging out, flushes the store, so nothing outlives the session.
//!
//! Without `NOTIFY_SOCKET` (strata-core run by hand) storing does nothing,
//! and the owners take their inhibitors again on start.

use std::ffi::OsString;

pub use strata_ipc::fdstore::take_passed;

use crate::logind::Held;

/// Where inhibitors are kept across a restart (systemd's store; nothing in
/// tests).
pub trait FdStore: Send + Sync {
    /// Keeps a copy of `held`'s fd as `name`. Does nothing for a `held`
    /// without one.
    fn store(&self, name: &str, held: &Held);
    /// Lets go of every copy kept as `name`.
    fn remove(&self, name: &str);
}

/// Stores nothing (no systemd, and the tests).
pub struct NoStore;

impl FdStore for NoStore {
    fn store(&self, _: &str, _: &Held) {}
    fn remove(&self, _: &str) {}
}

/// systemd's store, through `$NOTIFY_SOCKET`.
pub struct Systemd {
    socket: OsString,
}

impl Systemd {
    /// The store, if strata-core runs under systemd with a notify socket.
    pub fn from_env() -> Option<Self> {
        let socket = strata_ipc::fdstore::notify_socket()?;
        Some(Self { socket })
    }
}

impl FdStore for Systemd {
    fn store(&self, name: &str, held: &Held) {
        let Some(fd) = held.fd() else { return };
        if let Err(err) = strata_ipc::fdstore::store(&self.socket, name, fd) {
            tracing::warn!("fdstore: cannot store {name}: {err}; a restart will let it go");
        }
    }

    fn remove(&self, name: &str) {
        if let Err(err) = strata_ipc::fdstore::remove(&self.socket, name) {
            tracing::warn!("fdstore: cannot remove {name}: {err}");
        }
    }
}

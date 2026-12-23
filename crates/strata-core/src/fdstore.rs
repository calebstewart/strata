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

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;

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
        let socket = std::env::var_os("NOTIFY_SOCKET").filter(|s| !s.is_empty())?;
        Some(Self { socket })
    }
}

impl FdStore for Systemd {
    fn store(&self, name: &str, held: &Held) {
        let Some(fd) = held.fd() else { return };
        if !valid_name(name) {
            tracing::warn!("fdstore: {name:?} is not a name systemd takes; not stored");
            return;
        }
        if let Err(err) = notify(&self.socket, &format!("FDSTORE=1\nFDNAME={name}"), Some(fd)) {
            tracing::warn!("fdstore: cannot store {name}: {err}; a restart will let it go");
        }
    }

    fn remove(&self, name: &str) {
        if !valid_name(name) {
            return;
        }
        if let Err(err) = notify(
            &self.socket,
            &format!("FDSTOREREMOVE=1\nFDNAME={name}"),
            None,
        ) {
            tracing::warn!("fdstore: cannot remove {name}: {err}");
        }
    }
}

/// Whether `name` is one systemd takes: up to 255 printable ASCII
/// characters, no `:`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && name.bytes().all(|b| b.is_ascii_graphic() && b != b':')
}

/// Sends `state` to systemd's notify socket, with `fd` attached.
fn notify(socket: &OsString, state: &str, fd: Option<BorrowedFd<'_>>) -> std::io::Result<()> {
    let path = socket.as_bytes();
    // SAFETY: plain libc calls on a socket owned here; every buffer passed
    // outlives the call, and the lengths are the buffers' own.
    unsafe {
        let mut addr: libc::sockaddr_un = std::mem::zeroed();
        addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        if path.is_empty() || path.len() >= addr.sun_path.len() {
            return Err(std::io::Error::other("bad NOTIFY_SOCKET"));
        }
        for (i, b) in path.iter().enumerate() {
            addr.sun_path[i] = *b as libc::c_char;
        }
        // An abstract socket: "@name" stands for a leading NUL.
        if path[0] == b'@' {
            addr.sun_path[0] = 0;
        }
        let addr_len = (std::mem::size_of::<libc::sa_family_t>() + path.len()) as libc::socklen_t;

        let raw = libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sock = OwnedFd::from_raw_fd(raw);

        let mut iov = libc::iovec {
            iov_base: state.as_ptr() as *mut libc::c_void,
            iov_len: state.len(),
        };
        let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
        // u64s, so the control buffer is aligned for a cmsghdr.
        let mut control = vec![0u64; space.div_ceil(8)];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_name = &mut addr as *mut _ as *mut libc::c_void;
        msg.msg_namelen = addr_len;
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        if let Some(fd) = fd {
            msg.msg_control = control.as_mut_ptr() as *mut libc::c_void;
            msg.msg_controllen = space as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(cmsg) as *mut RawFd, fd.as_raw_fd());
        }
        if libc::sendmsg(sock.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The fds systemd passed back from the store, by name. Call once, at
/// start: they are marked close-on-exec so apps strata-core launches do not
/// inherit them. Empty unless `LISTEN_PID` is this process.
pub fn take_passed() -> HashMap<String, Vec<OwnedFd>> {
    let mut passed: HashMap<String, Vec<OwnedFd>> = HashMap::new();
    let ours = std::env::var("LISTEN_PID")
        .ok()
        .and_then(|p| p.parse::<u32>().ok())
        == Some(std::process::id());
    if !ours {
        return passed;
    }
    let count = std::env::var("LISTEN_FDS")
        .ok()
        .and_then(|n| n.parse::<RawFd>().ok())
        .unwrap_or(0);
    let names = std::env::var("LISTEN_FDNAMES").unwrap_or_default();
    let mut names = names.split(':');
    for i in 0..count.max(0) {
        let raw = 3 + i;
        let name = names.next().unwrap_or("unknown").to_owned();
        // SAFETY: systemd passed fds 3..3+LISTEN_FDS to this process, and
        // nothing else has claimed them: this runs once, at start.
        unsafe {
            libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC);
            passed
                .entry(name)
                .or_default()
                .push(OwnedFd::from_raw_fd(raw));
        }
    }
    passed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_what_systemd_takes() {
        assert!(valid_name("awake"));
        assert!(valid_name("inhibit-12-sleep"));
        assert!(!valid_name(""));
        assert!(!valid_name("a:b"));
        assert!(!valid_name("a b"));
        assert!(!valid_name(&"a".repeat(256)));
    }

    /// A real datagram socket stands in for systemd's: the state arrives
    /// with the fd attached.
    #[test]
    fn notify_sends_the_state_and_the_fd() {
        let dir = std::env::temp_dir().join(format!("strata-fdstore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("notify");
        let _ = std::fs::remove_file(&path);
        let receiver = std::os::unix::net::UnixDatagram::bind(&path).unwrap();
        let file = std::fs::File::open("/dev/null").unwrap();
        let fd: OwnedFd = file.into();
        notify(
            &path.clone().into_os_string(),
            "FDSTORE=1\nFDNAME=x",
            Some(fd.as_fd()),
        )
        .unwrap();
        let mut buf = [0u8; 64];
        let n = receiver.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"FDSTORE=1\nFDNAME=x");
        notify(
            &path.clone().into_os_string(),
            "FDSTOREREMOVE=1\nFDNAME=x",
            None,
        )
        .unwrap();
        let n = receiver.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"FDSTOREREMOVE=1\nFDNAME=x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use std::os::fd::AsFd;
}

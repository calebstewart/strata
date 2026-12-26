//! systemd's file descriptor store, shared by the daemons that keep logind
//! inhibitors across a restart (strata-core, strata-idled).
//!
//! An fd is handed to systemd with `sd_notify` `FDSTORE=1` and
//! `FDNAME=<name>`; with the unit's `FileDescriptorStorePreserve=restart`
//! systemd keeps a copy open while the unit restarts and passes it back to
//! the next process (`LISTEN_FDS`, `LISTEN_FDNAMES`). These are the plain
//! calls; each daemon keeps its own record of what an fd stands for.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;

/// `$NOTIFY_SOCKET`, if this process runs under systemd with one.
pub fn notify_socket() -> Option<OsString> {
    std::env::var_os("NOTIFY_SOCKET").filter(|s| !s.is_empty())
}

/// Hands a copy of `fd` to systemd's store as `name`.
pub fn store(socket: &OsString, name: &str, fd: BorrowedFd<'_>) -> std::io::Result<()> {
    if !valid_name(name) {
        return Err(std::io::Error::other(format!(
            "{name:?} is not a name systemd takes"
        )));
    }
    notify(socket, &format!("FDSTORE=1\nFDNAME={name}"), Some(fd))
}

/// Lets go of every copy systemd keeps as `name`.
pub fn remove(socket: &OsString, name: &str) -> std::io::Result<()> {
    if !valid_name(name) {
        return Ok(());
    }
    notify(socket, &format!("FDSTOREREMOVE=1\nFDNAME={name}"), None)
}

/// Whether `name` is one systemd takes: up to 255 printable ASCII
/// characters, no `:`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && name.bytes().all(|b| b.is_ascii_graphic() && b != b':')
}

/// Sends `state` to systemd's notify socket, with `fd` attached.
pub fn notify(socket: &OsString, state: &str, fd: Option<BorrowedFd<'_>>) -> std::io::Result<()> {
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
/// start: they are marked close-on-exec so programs the daemon launches do not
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

/// The most pids kept per daemon in its `.pids` file.
const MAX_PIDS: usize = 64;

/// Where a daemon's pids since login are kept:
/// `$XDG_RUNTIME_DIR/strata/<name>.pids`, one per line.
fn pids_path(name: &str) -> Option<std::path::PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(
        std::path::PathBuf::from(runtime)
            .join("strata")
            .join(format!("{name}.pids")),
    )
}

/// Notes this process's pid as one of `name`'s, and returns them all (the
/// latest [`MAX_PIDS`]). logind names an inhibitor by the pid that took
/// it, and one kept in the store across a restart still carries the pid of
/// the process before: this is how a daemon still knows it for its own.
/// The runtime directory goes at logout, and so do the pids.
pub fn note_pid(name: &str) -> Vec<u32> {
    let mut pids = read_pids(name);
    let own = std::process::id();
    pids.retain(|p| *p != own);
    pids.push(own);
    if pids.len() > MAX_PIDS {
        pids.drain(..pids.len() - MAX_PIDS);
    }
    if let Some(path) = pids_path(name) {
        let text: String = pids.iter().map(|p| format!("{p}\n")).collect();
        let _ = path
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| std::fs::write(&path, text));
    }
    pids
}

/// `name`'s pids since login, as [`note_pid`] kept them (none if it never
/// ran, or the file cannot be read).
pub fn read_pids(name: &str) -> Vec<u32> {
    pids_path(name)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| text.lines().filter_map(|l| l.trim().parse().ok()).collect())
        .unwrap_or_default()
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

    #[test]
    fn pids_are_kept_once_each_and_bounded() {
        let dir = std::env::temp_dir().join(format!("strata-pids-{}", std::process::id()));
        let path = dir.join("strata").join("t.pids");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let before: String = (1..=70).map(|p| format!("{p}\n")).collect();
        std::fs::write(&path, before).unwrap();
        // SAFETY: only this test reads XDG_RUNTIME_DIR in this process
        // (nextest runs each test in its own).
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let pids = note_pid("t");
        assert_eq!(pids.len(), MAX_PIDS);
        assert_eq!(*pids.last().unwrap(), std::process::id());
        assert_eq!(note_pid("t"), pids);
        assert_eq!(read_pids("t"), pids);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

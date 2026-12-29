//! Which process an agent runs in: its pid and when that process started,
//! so a pid the system gave to another process is not taken for the agent.

use std::path::{Path, PathBuf};

/// Where processes' start times are read.
#[derive(Debug, Clone)]
pub enum Processes {
    /// A `/proc`: the system's, or a fake one in tests.
    Proc(PathBuf),
    /// The kernel: macOS has no `/proc`.
    #[cfg(target_os = "macos")]
    Kernel,
}

impl Processes {
    /// This machine's.
    pub fn system() -> Self {
        #[cfg(target_os = "macos")]
        return Self::Kernel;
        #[cfg(not(target_os = "macos"))]
        Self::Proc("/proc".into())
    }

    /// When `pid` started, on the system's own scale: only good for
    /// comparing. `None` when there is no such process, or it is a zombie
    /// on macOS.
    pub(crate) fn start(&self, pid: i64) -> Option<u64> {
        match self {
            Self::Proc(root) => proc_start(root, pid),
            #[cfg(target_os = "macos")]
            Self::Kernel => kernel_start(pid),
        }
    }
}

impl From<&Path> for Processes {
    fn from(root: &Path) -> Self {
        Self::Proc(root.into())
    }
}

/// Clock ticks after boot, from `stat`.
fn proc_start(root: &Path, pid: i64) -> Option<u64> {
    let text = std::fs::read_to_string(root.join(pid.to_string()).join("stat")).ok()?;
    // The command name is in parentheses and may contain anything, so
    // count fields after the last ')'. starttime is field 22; the text
    // after ')' starts at field 3.
    let rest = &text[text.rfind(')')? + 1..];
    rest.split_whitespace().nth(22 - 3)?.parse().ok()
}

/// Microseconds since the epoch.
#[cfg(target_os = "macos")]
fn kernel_start(pid: i64) -> Option<u64> {
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: all zeroes is a valid `proc_bsdinfo` (integers only), and
    // `proc_pidinfo` writes at most `size` bytes to it.
    let (info, read) = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let read = libc::proc_pidinfo(
            pid.try_into().ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        );
        (info, read)
    };
    (read == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_has_a_start_time_until_it_is_gone() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let pid = i64::from(child.id());
        let start = Processes::system().start(pid);
        assert!(start.is_some());
        assert_eq!(Processes::system().start(pid), start);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_ne!(Processes::system().start(pid), start);
    }
}

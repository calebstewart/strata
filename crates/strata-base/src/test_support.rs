//! Helpers shared by the tests.

use std::path::Path;
use std::process::Command;

/// Writes an executable (a stand-in for git, gh, a player) at `path`.
///
/// Not with `std::fs::write` and a chmod. While this process holds the file
/// open for writing, a child that another test thread is forking inherits
/// that descriptor until it execs, and running the file meanwhile fails
/// with ETXTBSY ("Text file busy"). The tests fork all the time (git, sh)
/// from parallel threads, so a stand-in now and then never ran: a fetch that
/// silently did nothing, a checkout test that saw no new commits. Here the
/// content goes to a staging file, and `install` copies it into place: only
/// the `install` child ever has `path` open for writing, and no test thread
/// forks from it.
pub fn write_executable(path: &Path, content: impl AsRef<[u8]>) {
    let mut staged = path.as_os_str().to_owned();
    staged.push(".staged");
    std::fs::write(&staged, content).unwrap();
    let status = Command::new("install")
        .arg("-m755")
        .arg(&staged)
        .arg(path)
        .status()
        .expect("run install");
    assert!(status.success(), "install {} failed", path.display());
    std::fs::remove_file(&staged).unwrap();
}

//! The lock screen, as seen through Quickshell's IPC (`quickshell ipc`).
//!
//! Quickshell's IPC protocol is private to Quickshell, so this runs the
//! `quickshell ipc` client rather than speaking it. The lock screen exposes
//! exactly six things on its `lock` target: `lock()`, `lockFromDesktop()`,
//! `getStatus()`, `setPasswordRequired()`, `resumed()` (the machine woke:
//! read the wall clock again) and the `statusChanged` signal.
//! There is no unlock
//! function, so nothing that can reach the IPC socket can unlock the session;
//! the most `setPasswordRequired(false)` can do is offer the fingerprint
//! unlock the lock screen was configured with.

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::UnboundedSender;

use crate::machine::{Event, UiStatus};

/// The IPC target the lock screen registers (`IpcHandler { target: "lock" }`).
const TARGET: &str = "lock";

/// A call that takes longer than this is treated as a dead lock screen.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// How long to give a fresh `ipc listen` to register before asking for the
/// current status, so a change in between is not missed.
const LISTEN_SETTLE: Duration = Duration::from_millis(300);

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quickshell {
    /// The `quickshell` executable.
    pub program: PathBuf,
    /// The lock screen's config directory; Quickshell finds the running
    /// instance by it.
    pub config: PathBuf,
}

impl Quickshell {
    fn ipc(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .arg("ipc")
            .arg("--path")
            .arg(&self.config)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command
    }

    /// Calls a lock screen function that returns its status, and returns that
    /// status.
    ///
    /// `quickshell ipc` exits 0 whenever it reached an instance, even if the
    /// call itself failed ("Target not found.", "Not ready to accept queries
    /// yet."), and Qt may print warnings on stdout. So success is judged by
    /// the output: the call worked only if it printed a status. Both lock
    /// screen functions return one for exactly this reason.
    async fn call(&self, function: &str, args: &[&str]) -> io::Result<UiStatus> {
        let mut command = self.ipc();
        command.args(["call", TARGET, function]).args(args);
        let output = tokio::time::timeout(CALL_TIMEOUT, command.output())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "quickshell ipc timed out"))??;
        let stdout = String::from_utf8_lossy(&output.stdout);
        match stdout.lines().rev().find_map(UiStatus::parse) {
            Some(status) if output.status.success() => Ok(status),
            _ => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Err(io::Error::other(format!(
                    "quickshell ipc call {TARGET} {function} failed ({}): {} {}",
                    output.status,
                    stdout.trim(),
                    stderr.trim()
                )))
            }
        }
    }

    /// Asks the lock screen to lock, returning its status right after.
    /// Locking an already locked screen does nothing.
    pub async fn lock(&self) -> io::Result<UiStatus> {
        self.call("lock", &[]).await
    }

    /// The same, for a lock taken while the session is in use: with the
    /// desktop fade configured, the lock screen fades in from the desktop.
    /// Never for taking a lock back or before suspend, which must not show
    /// the desktop at all. A lock screen without this function (one built
    /// before it) is locked with plain `lock()` instead.
    pub async fn lock_from_desktop(&self) -> io::Result<UiStatus> {
        match self.call("lockFromDesktop", &[]).await {
            Ok(status) => Ok(status),
            Err(_) => self.lock().await,
        }
    }

    pub async fn status(&self) -> io::Result<UiStatus> {
        self.call("getStatus", &[]).await
    }

    /// Tells the lock screen whether only a password may unlock it (the login
    /// keyring is locked, and a fingerprint cannot unlock it).
    pub async fn set_password_required(&self, required: bool) -> io::Result<UiStatus> {
        let arg = if required { "true" } else { "false" };
        self.call("setPasswordRequired", &[arg]).await
    }

    /// Tells the lock screen the machine just resumed, so its clock reads
    /// the wall time again rather than waiting out a timer that stood still
    /// through the suspend (#396).
    pub async fn resumed(&self) -> io::Result<UiStatus> {
        self.call("resumed", &[]).await
    }

    fn listen(&self) -> io::Result<Child> {
        let mut command = self.ipc();
        command
            .args(["listen", TARGET, "statusChanged"])
            .stdout(Stdio::piped());
        command.spawn()
    }
}

/// Follows the lock screen for as long as the daemon runs: reports its status
/// as [`Event::Ui`] and its disappearance as [`Event::UiLost`], reconnecting
/// whenever it comes back. Returns only when the receiver is gone.
pub async fn watch(quickshell: Quickshell, events: UnboundedSender<Event>) {
    let mut connected = false;
    let mut retry = RETRY_MIN;
    // Failures are logged once per outage, not once per retry.
    let mut failing = false;

    loop {
        match connect_and_follow(&quickshell, &events, &mut connected).await {
            Ok(()) => failing = false,
            Err(error) => {
                if !failing {
                    eprintln!("strata-lockd: lock screen unreachable: {error}");
                    failing = true;
                }
            }
        }

        if connected {
            connected = false;
            retry = RETRY_MIN;
            if events.send(Event::UiLost).is_err() {
                return;
            }
        }
        if events.is_closed() {
            return;
        }

        tokio::time::sleep(retry).await;
        retry = (retry * 2).min(RETRY_MAX);
    }
}

async fn connect_and_follow(
    quickshell: &Quickshell,
    events: &UnboundedSender<Event>,
    connected: &mut bool,
) -> io::Result<()> {
    let mut child = quickshell.listen()?;
    tokio::time::sleep(LISTEN_SETTLE).await;

    let status = quickshell.status().await?;
    *connected = true;
    if events.send(Event::Ui(status)).is_err() {
        return Ok(());
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("quickshell ipc listen has no stdout"))?;
    let mut lines = BufReader::new(stdout).lines();
    while let Some(line) = lines.next_line().await? {
        match UiStatus::parse(&line) {
            Some(status) => {
                if events.send(Event::Ui(status)).is_err() {
                    return Ok(());
                }
            }
            None => eprintln!("strata-lockd: ignoring unexpected lock screen status {line:?}"),
        }
    }

    // The listener exits when the instance it was attached to goes away.
    let _ = child.wait().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tokio::sync::mpsc;

    /// A stand-in for `quickshell` that answers from files in its "config"
    /// directory: `status` is what getStatus returns, `events` is what
    /// `listen` prints before the instance "dies", and `lock` calls are
    /// appended to `calls`. A file named `down` makes every call fail.
    fn fake_quickshell(name: &str) -> (Quickshell, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("strata-lockd-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        let program = dir.join("quickshell");
        // Staged and then installed, never written in place: while this
        // process holds the file open for writing, a child another test
        // thread is forking inherits the descriptor until it execs, and
        // running the file meanwhile fails with ETXTBSY.
        let staged = dir.join("quickshell.staged");
        fs::write(
            &staged,
            r#"#!/bin/sh
# Invoked as: quickshell ipc --path <dir> <call|listen> lock <name> [arg]
dir=$3
if [ -e "$dir/down" ]; then echo "no running instance" >&2; exit 1; fi
# A reachable instance that cannot answer still exits 0, as quickshell does.
if [ -e "$dir/notarget" ]; then echo "Target not found." >&2; exit 0; fi
case "$4 $6" in
  "call getStatus") cat "$dir/status" ;;
  "call lock") echo lock >> "$dir/calls"; echo locking ;;
  "call lockFromDesktop")
    if [ -e "$dir/nodesktop" ]; then echo "Function not found." >&2; exit 0; fi
    echo lockFromDesktop >> "$dir/calls"; echo locking ;;
  "call setPasswordRequired") echo "$7" >> "$dir/required"; cat "$dir/status" ;;
  "call resumed") touch "$dir/resumed"; cat "$dir/status" ;;
  # Give the caller time to read the status first, as a real listener
  # would sit idle until something changes.
  "listen statusChanged") sleep 1; cat "$dir/events" 2>/dev/null; touch "$dir/down" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
"#,
        )
        .expect("write fake quickshell");
        let installed = std::process::Command::new("install")
            .arg("-m755")
            .arg(&staged)
            .arg(&program)
            .status()
            .expect("run install");
        assert!(installed.success(), "install the fake quickshell");
        (
            Quickshell {
                program,
                config: dir.clone(),
            },
            dir,
        )
    }

    fn write(dir: &Path, file: &str, contents: &str) {
        fs::write(dir.join(file), contents).expect("write test file");
    }

    #[tokio::test]
    async fn status_and_lock() {
        let (quickshell, dir) = fake_quickshell("status");
        write(&dir, "status", "locked\n");
        assert_eq!(quickshell.status().await.expect("status"), UiStatus::Locked);

        // Qt can print warnings on stdout ahead of the answer.
        write(&dir, "status", "  WARN: Detected locale \"C\"\nidle\n");
        assert_eq!(quickshell.status().await.expect("status"), UiStatus::Idle);

        assert_eq!(quickshell.lock().await.expect("lock"), UiStatus::Locking);
        quickshell.lock().await.expect("lock");
        assert_eq!(
            quickshell
                .lock_from_desktop()
                .await
                .expect("lock from desktop"),
            UiStatus::Locking
        );
        // A lock screen without lockFromDesktop is still locked, plainly.
        write(&dir, "nodesktop", "");
        quickshell
            .lock_from_desktop()
            .await
            .expect("lock from desktop, fallback");
        fs::remove_file(dir.join("nodesktop")).expect("remove nodesktop");
        assert_eq!(
            fs::read_to_string(dir.join("calls")).expect("calls"),
            "lock\nlock\nlockFromDesktop\nlock\n"
        );

        write(&dir, "status", "locked\n");
        assert_eq!(
            quickshell
                .set_password_required(true)
                .await
                .expect("set required"),
            UiStatus::Locked
        );
        quickshell
            .set_password_required(false)
            .await
            .expect("clear required");
        assert_eq!(
            fs::read_to_string(dir.join("required")).expect("required"),
            "true\nfalse\n"
        );

        assert_eq!(
            quickshell.resumed().await.expect("resumed"),
            UiStatus::Locked
        );
        assert!(dir.join("resumed").exists());

        write(&dir, "status", "open sesame\n");
        assert!(quickshell.status().await.is_err());

        // Reached the instance but the call failed: exit 0, no status.
        write(&dir, "notarget", "");
        assert!(quickshell.status().await.is_err());
        assert!(quickshell.lock().await.is_err());
        fs::remove_file(dir.join("notarget")).expect("remove notarget");

        write(&dir, "down", "");
        assert!(quickshell.status().await.is_err());
        assert!(quickshell.lock().await.is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn watch_reports_status_changes_and_loss() {
        let (quickshell, dir) = fake_quickshell("watch");
        write(&dir, "status", "idle\n");
        write(&dir, "events", "locking\nbogus\nlocked\n");

        let (tx, mut rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(watch(quickshell, tx));

        let mut seen = Vec::new();
        while seen.len() < 4 {
            let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("event in time")
                .expect("channel open");
            seen.push(event);
        }
        assert_eq!(
            seen,
            vec![
                Event::Ui(UiStatus::Idle),
                Event::Ui(UiStatus::Locking),
                Event::Ui(UiStatus::Locked),
                Event::UiLost,
            ]
        );

        // It keeps retrying while the instance is down, and reconnects once it
        // is back.
        fs::remove_file(dir.join("down")).expect("bring back up");
        write(&dir, "events", "");
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("event in time")
            .expect("channel open");
        assert_eq!(event, Event::Ui(UiStatus::Idle));

        drop(rx);
        let _ = tokio::time::timeout(Duration::from_secs(10), task).await;
        let _ = fs::remove_dir_all(&dir);
    }
}

//! strata-lockd: connects logind to the strata lock screen.
//!
//! The lock screen is its own Quickshell instance. Quickshell has no D-Bus
//! client, so this small daemon watches logind for it and drives it over
//! Quickshell IPC:
//!
//! - logind's `Lock` signal on our session (`loginctl lock-session`,
//!   hypridle's `lock_cmd`/`before_sleep_cmd`) locks the screen;
//! - a sleep *delay* inhibitor is held while the session is unlocked, and on
//!   `PrepareForSleep` it is released only once the lock screen reports the
//!   compositor has confirmed the lock, so resume never shows the desktop;
//! - if the lock screen crashes while locked, the compositor keeps the session
//!   locked (ext-session-lock) and this daemon tells the restarted instance to
//!   take the lock back (Hyprland's `misc:allow_session_lock_restore`).
//!
//! It cannot unlock anything: the lock screen has no unlock IPC, and logind's
//! `Unlock` signal is ignored. Only a successful PAM conversation inside the
//! lock screen unlocks.
//!
//! `strata-lockd lock` is the one-shot form for Hyprland's start-locked
//! handover (`--locked-cmd`): it waits for the lock screen to come up and
//! locks it.

mod logind;
mod machine;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{mpsc, Notify};

use crate::logind::Logind;
use crate::machine::{Action, Event, Machine, UiStatus};
use crate::ui::Quickshell;

/// Minimum gap between lock requests, so a compositor that keeps refusing the
/// lock is retried steadily rather than in a tight loop.
const LOCK_RETRY_GAP: Duration = Duration::from_millis(500);

const USAGE: &str = "\
usage: strata-lockd daemon --quickshell <path> --config <dir> [--session <id>]
       strata-lockd lock   --quickshell <path> --config <dir> [--timeout <seconds>]
       strata-lockd --version

  daemon  Follow logind and keep the lock screen locked when it should be.
  lock    Lock now, waiting up to --timeout seconds (default 60) for the
          lock screen to come up. For Hyprland's --locked-cmd.

  --quickshell  the quickshell executable
  --config      the lock screen's Quickshell config directory
  --session     logind session id (default: $XDG_SESSION_ID, else logind's
                \"auto\" session, the user's graphical session)";

#[derive(Debug, PartialEq)]
enum Command {
    Daemon {
        quickshell: Quickshell,
        session: Option<String>,
    },
    Lock {
        quickshell: Quickshell,
        timeout: Duration,
    },
    Version,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut args = args.into_iter();
    let verb = args.next().ok_or("missing command")?;
    if verb == "--version" || verb == "-V" {
        return Ok(Command::Version);
    }

    let mut program = None;
    let mut config = None;
    let mut session = None;
    let mut timeout = Duration::from_secs(60);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--quickshell" => program = Some(PathBuf::from(value()?)),
            "--config" => config = Some(PathBuf::from(value()?)),
            "--session" if verb == "daemon" => session = Some(value()?),
            "--timeout" if verb == "lock" => {
                let raw = value()?;
                let seconds: u64 = raw
                    .parse()
                    .map_err(|_| format!("--timeout must be whole seconds, got {raw:?}"))?;
                timeout = Duration::from_secs(seconds);
            }
            _ => return Err(format!("unexpected argument {flag:?}")),
        }
    }

    let quickshell = Quickshell {
        program: program.ok_or("--quickshell is required")?,
        config: config.ok_or("--config is required")?,
    };
    match verb.as_str() {
        "daemon" => Ok(Command::Daemon {
            quickshell,
            session: session.or_else(|| std::env::var("XDG_SESSION_ID").ok()),
        }),
        "lock" => Ok(Command::Lock {
            quickshell,
            timeout,
        }),
        _ => Err(format!("unknown command {verb:?}")),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)) {
        Ok(Command::Version) => {
            println!("strata-lockd {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Lock {
            quickshell,
            timeout,
        }) => lock_once(&quickshell, timeout).await,
        Ok(Command::Daemon {
            quickshell,
            session,
        }) => match daemon(quickshell, session).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("strata-lockd: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("strata-lockd: {error}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Hyprland's `--locked-cmd`: the compositor is already force-locked and is
/// waiting for a real lock client. The lock screen is a systemd user service
/// that may not be up yet, so keep asking until it answers.
async fn lock_once(quickshell: &Quickshell, timeout: Duration) -> ExitCode {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        // `Idle` straight after the request means the lock was refused at
        // once (no lock surface, protocol unsupported): keep trying.
        let error = match quickshell.lock().await {
            Ok(UiStatus::Locking | UiStatus::Locked) => return ExitCode::SUCCESS,
            Ok(status) => format!("lock screen is {status:?} after the request"),
            Err(error) => error.to_string(),
        };
        if tokio::time::Instant::now() >= deadline {
            eprintln!(
                "strata-lockd: the lock screen did not accept the lock within {}s \
                 (the session stays locked with no lock screen attached): {error}",
                timeout.as_secs()
            );
            return ExitCode::FAILURE;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn daemon(quickshell: Quickshell, session: Option<String>) -> Result<(), String> {
    let logind = Logind::connect(session.as_deref())
        .await
        .map_err(|e| format!("cannot reach logind: {e}"))?;
    eprintln!(
        "strata-lockd: watching {} for {}",
        logind.session_path(),
        quickshell.config.display()
    );

    // Read before anything else so a lock held across a daemon restart is
    // picked back up. Unreadable means "assume unlocked": the lock screen
    // reports its own state as soon as it is reachable, and a locked one is
    // adopted then.
    let hint = logind.locked_hint().await.unwrap_or_else(|e| {
        eprintln!("strata-lockd: cannot read LockedHint: {e}");
        false
    });

    let (events_tx, mut events) = mpsc::unbounded_channel();
    let lock_wanted = Arc::new(Notify::new());

    let mut watcher = tokio::spawn(ui::watch(quickshell.clone(), events_tx.clone()));
    let mut requester = tokio::spawn(request_locks(
        quickshell,
        lock_wanted.clone(),
        events_tx.clone(),
    ));

    let mut terminate = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;

    let mut machine = Machine::new();
    let mut inhibitor = None;
    let startup = machine.start(hint);
    perform(startup, &logind, &lock_wanted, &mut inhibitor).await;

    let forward = logind.forward(events_tx);
    tokio::pin!(forward);

    loop {
        tokio::select! {
            Some(event) = events.recv() => {
                if event == Event::UnlockRequested {
                    eprintln!(
                        "strata-lockd: ignoring logind Unlock; the lock screen \
                         only unlocks after authentication"
                    );
                }
                let actions = machine.handle(event);
                perform(actions, &logind, &lock_wanted, &mut inhibitor).await;
            }
            result = &mut forward => {
                return Err(match result {
                    Ok(()) => "logind forwarding stopped".to_string(),
                    Err(e) => format!("lost logind: {e}"),
                });
            }
            _ = &mut watcher => return Err("lock screen watcher stopped".to_string()),
            _ = &mut requester => return Err("lock requester stopped".to_string()),
            _ = terminate.recv() => return Ok(()),
            _ = interrupt.recv() => return Ok(()),
        }
    }
}

async fn perform(
    actions: Vec<Action>,
    logind: &Logind,
    lock_wanted: &Notify,
    inhibitor: &mut Option<zbus::zvariant::OwnedFd>,
) {
    for action in actions {
        match action {
            Action::RequestLock => lock_wanted.notify_one(),
            Action::TakeInhibitor => {
                if inhibitor.is_none() {
                    match logind.inhibit_sleep().await {
                        Ok(fd) => *inhibitor = Some(fd),
                        Err(e) => eprintln!(
                            "strata-lockd: cannot take a sleep delay inhibitor, \
                             so suspend will not wait for the lock screen: {e}"
                        ),
                    }
                }
            }
            Action::ReleaseInhibitor => *inhibitor = None,
            Action::SetLockedHint(locked) => {
                if let Err(e) = logind.set_locked_hint(locked).await {
                    eprintln!("strata-lockd: cannot set LockedHint to {locked}: {e}");
                }
            }
        }
    }
}

/// Sends lock requests to the lock screen, one at a time. `Notify` coalesces
/// requests made while one is in flight. Each request returns the status
/// right after it, which is fed back so the machine hears the outcome even if
/// the `ipc listen` stream missed it.
async fn request_locks(
    quickshell: Quickshell,
    wanted: Arc<Notify>,
    events: mpsc::UnboundedSender<Event>,
) {
    loop {
        wanted.notified().await;
        match quickshell.lock().await {
            Ok(status) => {
                if events.send(Event::Ui(status)).is_err() {
                    return;
                }
            }
            // The watcher sees the lock screen come back and reports `Idle`,
            // which requests the lock again.
            Err(e) => eprintln!("strata-lockd: lock request failed: {e}"),
        }
        tokio::time::sleep(LOCK_RETRY_GAP).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn qs() -> Quickshell {
        Quickshell {
            program: "/bin/qs".into(),
            config: "/cfg".into(),
        }
    }

    #[test]
    fn parses_daemon() {
        let parsed = parse_args(args(&[
            "daemon",
            "--quickshell",
            "/bin/qs",
            "--config",
            "/cfg",
            "--session",
            "3",
        ]));
        assert_eq!(
            parsed,
            Ok(Command::Daemon {
                quickshell: qs(),
                session: Some("3".into())
            })
        );
    }

    #[test]
    fn parses_lock() {
        let parsed = parse_args(args(&[
            "lock",
            "--config",
            "/cfg",
            "--quickshell",
            "/bin/qs",
            "--timeout",
            "5",
        ]));
        assert_eq!(
            parsed,
            Ok(Command::Lock {
                quickshell: qs(),
                timeout: Duration::from_secs(5)
            })
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse_args(args(&[])).is_err());
        assert!(parse_args(args(&["lock", "--config", "/cfg"])).is_err());
        assert!(parse_args(args(&["lock", "--quickshell"])).is_err());
        assert!(parse_args(args(&["unlock", "--quickshell", "q", "--config", "c"])).is_err());
        assert!(parse_args(args(&[
            "lock",
            "--quickshell",
            "q",
            "--config",
            "c",
            "--session",
            "1"
        ]))
        .is_err());
        assert!(parse_args(args(&[
            "lock",
            "--quickshell",
            "q",
            "--config",
            "c",
            "--timeout",
            "soon"
        ]))
        .is_err());
        assert_eq!(parse_args(args(&["--version"])), Ok(Command::Version));
    }
}

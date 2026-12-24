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
//!   take the lock back (Hyprland's `misc:allow_session_lock_restore`);
//! - with `--unlocked-unit`, the first time the session is unlocked it starts
//!   that systemd user unit (`strata-unlocked.target`), so apps that read
//!   secrets at login wait for the password that unlocks the keyring;
//! - with `--keyring`, while locked it tells the lock screen whether the login
//!   keyring is locked, and so whether only the password may unlock
//!   (a fingerprint cannot unlock the keyring; see keyring.rs);
//! - with `--keyring-lock-on-sleep`, it locks the login keyring before every
//!   sleep, before letting the sleep go ahead, so a closed lid never carries
//!   an unlocked keyring. The next unlock needs the password, which unlocks
//!   it again.
//!
//! It cannot unlock anything: the lock screen has no unlock IPC, and logind's
//! `Unlock` signal is ignored. Only a successful PAM conversation inside the
//! lock screen unlocks.
//!
//! `strata-lockd lock` is the one-shot form for Hyprland's start-locked
//! handover (`--locked-cmd`): it waits for the lock screen to come up and
//! locks it.

mod keyring;
mod logind;
mod machine;
mod systemd;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{mpsc, watch, Notify};

use crate::logind::Logind;
use crate::machine::{Action, Event, Machine, UiStatus, UNLOCKED_GRACE};
use crate::ui::Quickshell;

/// Minimum gap between lock requests, so a compositor that keeps refusing the
/// lock is retried steadily rather than in a tight loop.
const LOCK_RETRY_GAP: Duration = Duration::from_millis(500);

/// The most a sleep waits for the keyring lock: locking it and telling the
/// lock screen. logind gives every delay inhibitor 5 s in all by default
/// (`InhibitDelayMaxSec`), and the screen lock needs its share.
const KEYRING_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

const USAGE: &str = "\
usage: strata-lockd daemon --quickshell <path> --config <dir> [--session <id>]
                           [--unlocked-unit <unit>] [--keyring]
                           [--keyring-lock-on-sleep]
       strata-lockd lock   --quickshell <path> --config <dir> [--timeout <seconds>]
       strata-lockd --version

  daemon  Follow logind and keep the lock screen locked when it should be.
  lock    Lock now, waiting up to --timeout seconds (default 60) for the
          lock screen to come up. For Hyprland's --locked-cmd.

  --quickshell  the quickshell executable
  --config      the lock screen's Quickshell config directory
  --session     logind session id (default: $XDG_SESSION_ID, else logind's
                \"auto\" session, the user's graphical session)
  --unlocked-unit
                systemd user unit to start the first time the session is
                unlocked: by a password, or by coming up unlocked and staying
                that way for a few seconds
  --keyring     while locked, accept only the password while the login
                keyring is locked (it cannot be unlocked by fingerprint)
  --keyring-lock-on-sleep
                lock the login keyring before every sleep";

#[derive(Debug, Default, PartialEq)]
struct DaemonOptions {
    session: Option<String>,
    unlocked_unit: Option<String>,
    keyring: bool,
    keyring_lock_on_sleep: bool,
}

#[derive(Debug, PartialEq)]
enum Command {
    Daemon {
        quickshell: Quickshell,
        options: DaemonOptions,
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
    let mut options = DaemonOptions::default();
    let mut timeout = Duration::from_secs(60);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--quickshell" => program = Some(PathBuf::from(value()?)),
            "--config" => config = Some(PathBuf::from(value()?)),
            "--session" if verb == "daemon" => options.session = Some(value()?),
            "--unlocked-unit" if verb == "daemon" => options.unlocked_unit = Some(value()?),
            "--keyring" if verb == "daemon" => options.keyring = true,
            "--keyring-lock-on-sleep" if verb == "daemon" => options.keyring_lock_on_sleep = true,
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
        "daemon" => {
            if options.session.is_none() {
                options.session = std::env::var("XDG_SESSION_ID").ok();
            }
            Ok(Command::Daemon {
                quickshell,
                options,
            })
        }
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
            options,
        }) => match daemon(quickshell, options).await {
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
            Ok(UiStatus::Locking | UiStatus::Locked | UiStatus::Unlocking) => {
                return ExitCode::SUCCESS
            }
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

async fn daemon(quickshell: Quickshell, options: DaemonOptions) -> Result<(), String> {
    let logind = Logind::connect(options.session.as_deref())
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
    let lock_wanted = Arc::new(LockWanted::default());

    let mut watcher = tokio::spawn(ui::watch(quickshell.clone(), events_tx.clone()));
    // Without --keyring nothing reads the view; the lock screen then stays
    // password-only only if its own config says a keyring is in use.
    let (lock_view, lock_view_rx) = watch::channel(keyring::LockView::default());
    let telling = Arc::new(tokio::sync::Mutex::new(()));
    if options.keyring {
        tokio::spawn(keyring::follow(
            quickshell.clone(),
            lock_view_rx,
            telling.clone(),
        ));
    }
    let keyring_lock = options.keyring_lock_on_sleep.then(|| KeyringLock {
        quickshell: options.keyring.then(|| quickshell.clone()),
        telling,
        connection: None,
    });
    let mut requester = tokio::spawn(request_locks(
        quickshell.clone(),
        lock_wanted.clone(),
        events_tx.clone(),
    ));

    let mut terminate = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;

    let mut machine = Machine::new().locking_keyring_on_sleep(options.keyring_lock_on_sleep);
    let mut effects = Effects {
        logind: &logind,
        quickshell,
        lock_view: &lock_view,
        keyring_lock,
        lock_wanted,
        inhibitor: None,
        events: events_tx.clone(),
        unlocked_unit: options.unlocked_unit,
    };
    effects.perform(machine.start(hint)).await;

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
                if let Some(locked) = locks_screen(event) {
                    lock_view.send_if_modified(|view| update_lock_view(view, locked));
                }
                let actions = machine.handle(event);
                effects.perform(actions).await;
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

/// Whether an event says the lock screen is locked (`Some(true)`), is not
/// (`Some(false)`), or says nothing about it (`None`).
fn locks_screen(event: Event) -> Option<bool> {
    match event {
        Event::Ui(status) => Some(matches!(
            status,
            UiStatus::Locking | UiStatus::Locked | UiStatus::Unlocking
        )),
        Event::UiLost => Some(false),
        _ => None,
    }
}

/// Applies a lock screen report to the keyring follower's view, counting a
/// new lock each time it goes from unlocked to locked. Returns whether the
/// view changed.
fn update_lock_view(view: &mut keyring::LockView, locked: bool) -> bool {
    if locked == view.locked {
        return false;
    }
    view.locked = locked;
    if locked {
        view.lock += 1;
    }
    true
}

/// What locking the keyring on sleep needs.
struct KeyringLock {
    /// The lock screen to tell, when the keyring follower runs (`--keyring`:
    /// fingerprint unlock is on). Without it the lock screen is
    /// password-only anyway.
    quickshell: Option<Quickshell>,
    /// Shared with the follower: see [`keyring::follow`].
    telling: Arc<tokio::sync::Mutex<()>>,
    connection: Option<zbus::Connection>,
}

impl KeyringLock {
    /// Locks the keyring, then tells the lock screen it needs the password,
    /// so a fingerprint touched at resume cannot beat the follower's next
    /// poll.
    ///
    /// The keyring is locked first and outside `telling`: the follower can
    /// hold that for a slow check or a slow lock screen, and waiting for it
    /// must never cost the lock itself. A follower answer read before the
    /// lock and sent while we wait is overwritten by ours; if we time out
    /// waiting, the follower sees `keyring_locks` change and answers afresh.
    async fn lock(&mut self, view: &watch::Sender<keyring::LockView>) -> Result<(), String> {
        if !keyring::lock_default(&mut self.connection)
            .await
            .map_err(|e| format!("cannot lock the login keyring: {e}"))?
        {
            return Ok(());
        }
        // The follower answers afresh for this lock from now on.
        view.send_modify(|view| view.keyring_locks += 1);
        if let Some(quickshell) = &self.quickshell {
            let _telling = self.telling.lock().await;
            quickshell
                .set_password_required(true)
                .await
                .map_err(|e| format!("locked the keyring, but cannot tell the lock screen: {e}"))?;
        }
        Ok(())
    }
}

/// Where the machine's actions go.
struct Effects<'a> {
    logind: &'a Logind,
    quickshell: Quickshell,
    lock_view: &'a watch::Sender<keyring::LockView>,
    keyring_lock: Option<KeyringLock>,
    lock_wanted: Arc<LockWanted>,
    inhibitor: Option<zbus::zvariant::OwnedFd>,
    events: mpsc::UnboundedSender<Event>,
    unlocked_unit: Option<String>,
}

impl Effects<'_> {
    async fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::RequestLock => self.lock_wanted.request(false),
                Action::RequestLockFromDesktop => self.lock_wanted.request(true),
                Action::TakeInhibitor => {
                    if self.inhibitor.is_none() {
                        match self.logind.inhibit_sleep().await {
                            Ok(fd) => self.inhibitor = Some(fd),
                            Err(e) => eprintln!(
                                "strata-lockd: cannot take a sleep delay inhibitor, \
                                 so suspend will not wait for the lock screen: {e}"
                            ),
                        }
                    }
                }
                Action::ReleaseInhibitor => self.inhibitor = None,
                // Awaited, not spawned: the release that follows must wait
                // for it. Bounded, so a stuck keyring cannot hold sleep up.
                Action::LockKeyring => {
                    if let Some(keyring_lock) = self.keyring_lock.as_mut() {
                        match tokio::time::timeout(
                            KEYRING_LOCK_TIMEOUT,
                            keyring_lock.lock(self.lock_view),
                        )
                        .await
                        {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => eprintln!("strata-lockd: {e}; sleeping anyway"),
                            Err(_) => {
                                // A timed-out call may have left the
                                // connection mid-reply: start afresh.
                                keyring_lock.connection = None;
                                eprintln!(
                                    "strata-lockd: locking the login keyring took over {}s; \
                                     sleeping anyway",
                                    KEYRING_LOCK_TIMEOUT.as_secs()
                                );
                            }
                        }
                    }
                }
                // In its own task: the clock is cosmetic, and a slow lock
                // screen must not hold up taking the inhibitor back.
                Action::TellResumed => {
                    let quickshell = self.quickshell.clone();
                    tokio::spawn(async move {
                        if let Err(e) = quickshell.resumed().await {
                            eprintln!("strata-lockd: cannot tell the lock screen it resumed: {e}");
                        }
                    });
                }
                Action::SetLockedHint(locked) => {
                    if let Err(e) = self.logind.set_locked_hint(locked).await {
                        eprintln!("strata-lockd: cannot set LockedHint to {locked}: {e}");
                    }
                }
                Action::StartGrace => {
                    let events = self.events.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(UNLOCKED_GRACE).await;
                        let _ = events.send(Event::GraceElapsed);
                    });
                }
                // In its own task: a slow systemd must not hold up locking.
                Action::SessionUnlocked => {
                    if let Some(unit) = self.unlocked_unit.clone() {
                        tokio::spawn(async move {
                            match systemd::start_unit(&unit).await {
                                Ok(()) => {
                                    eprintln!("strata-lockd: session unlocked, started {unit}")
                                }
                                Err(e) => eprintln!("strata-lockd: cannot start {unit}: {e}"),
                            }
                        });
                    }
                }
            }
        }
    }
}

/// Lock requests waiting for [`request_locks`]. `Notify` coalesces them;
/// `opaque` remembers whether any of the coalesced ones had to be opaque,
/// which then wins over a fade from the desktop.
#[derive(Default)]
struct LockWanted {
    notify: Notify,
    opaque: AtomicBool,
}

impl LockWanted {
    fn request(&self, from_desktop: bool) {
        if !from_desktop {
            self.opaque.store(true, Ordering::SeqCst);
        }
        self.notify.notify_one();
    }

    /// Waits for a request; returns whether it may fade from the desktop.
    async fn next(&self) -> bool {
        self.notify.notified().await;
        !self.opaque.swap(false, Ordering::SeqCst)
    }
}

/// Sends lock requests to the lock screen, one at a time. `Notify` coalesces
/// requests made while one is in flight. Each request returns the status
/// right after it, which is fed back so the machine hears the outcome even if
/// the `ipc listen` stream missed it.
async fn request_locks(
    quickshell: Quickshell,
    wanted: Arc<LockWanted>,
    events: mpsc::UnboundedSender<Event>,
) {
    loop {
        let from_desktop = wanted.next().await;
        let reply = if from_desktop {
            quickshell.lock_from_desktop().await
        } else {
            quickshell.lock().await
        };
        match reply {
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
            "--unlocked-unit",
            "strata-unlocked.target",
            "--keyring",
            "--keyring-lock-on-sleep",
        ]));
        assert_eq!(
            parsed,
            Ok(Command::Daemon {
                quickshell: qs(),
                options: DaemonOptions {
                    session: Some("3".into()),
                    unlocked_unit: Some("strata-unlocked.target".into()),
                    keyring: true,
                    keyring_lock_on_sleep: true,
                },
            })
        );
    }

    #[test]
    fn keyring_is_daemon_only() {
        for flag in ["--keyring", "--keyring-lock-on-sleep"] {
            assert!(
                parse_args(args(&["lock", "--quickshell", "q", "--config", "c", flag])).is_err()
            );
        }
    }

    #[test]
    fn lock_view_counts_locks() {
        let mut view = keyring::LockView::default();
        let mut feed = |event| match locks_screen(event) {
            Some(locked) => update_lock_view(&mut view, locked),
            None => false,
        };
        assert!(!feed(Event::Ui(UiStatus::Idle)));
        assert!(feed(Event::Ui(UiStatus::Locking)));
        // Locking -> locked (or a stale "locking" after it) is the same lock.
        assert!(!feed(Event::Ui(UiStatus::Locked)));
        assert!(!feed(Event::Ui(UiStatus::Locking)));
        assert!(!feed(Event::PrepareForSleep));
        // Unlocked then locked again, however quickly: a new lock.
        assert!(feed(Event::Ui(UiStatus::Unlocked)));
        assert!(feed(Event::Ui(UiStatus::Locking)));
        // A crash and restart while locked is a new lock too: the restarted
        // lock screen starts password-only again.
        assert!(feed(Event::UiLost));
        assert!(feed(Event::Ui(UiStatus::Locked)));
        assert_eq!(
            view,
            keyring::LockView {
                locked: true,
                lock: 3,
                keyring_locks: 0,
            }
        );
    }

    #[test]
    fn unlocked_unit_is_daemon_only() {
        assert!(parse_args(args(&[
            "lock",
            "--quickshell",
            "q",
            "--config",
            "c",
            "--unlocked-unit",
            "x.target"
        ]))
        .is_err());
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

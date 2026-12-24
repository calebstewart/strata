//! The lock daemon's decisions, with no I/O.
//!
//! Every input (a logind signal, a status report from the lock screen) is an
//! [`Event`]; every side effect is an [`Action`] the caller performs. Keeping
//! the logic pure is what lets the tests walk through crashes, restarts and
//! suspends without a compositor or a system bus.
//!
//! Nothing here can unlock the session. The only thing the daemon can ask of
//! the lock screen is "lock"; unlocking happens inside the lock screen and
//! only after PAM reports success. What this machine tracks is whether the
//! session *should* be locked, so that a lock screen which restarted (and
//! therefore came back up unlocked, behind the compositor's crash screen) is
//! told to take the lock back.
//!
//! It also decides when the session has first been unlocked, so apps that
//! read secrets at startup (the comms space) wait until a typed password has
//! unlocked the keyring: see [`Action::SessionUnlocked`].
//!
//! With keyring locking on, it also locks the login keyring before every
//! sleep, so a closed lid never carries readable secrets: see
//! [`Action::LockKeyring`].

/// What the lock screen reports about itself (its `getStatus` IPC function and
/// `statusChanged` IPC signal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiStatus {
    /// Not locked, and not because anyone authenticated: the instance has just
    /// started, or a lock attempt was refused by the compositor.
    Idle,
    /// A lock was requested and the compositor has not confirmed it yet.
    Locking,
    /// The compositor confirmed every output is covered.
    Locked,
    /// Authenticated, and fading out: the session unlocks in a moment
    /// (a fixed, short wait). Still locked, but not to be suspended on, and
    /// a lock request now calls the unlock off.
    Unlocking,
    /// Unlocked after successful PAM authentication. The only status that
    /// means the user is back.
    Unlocked,
}

impl UiStatus {
    /// Parses the lock screen's status string. Anything unexpected is `None`,
    /// which the caller treats as "no usable report" rather than guessing.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "idle" => Some(Self::Idle),
            "locking" => Some(Self::Locking),
            "locked" => Some(Self::Locked),
            "unlocking" => Some(Self::Unlocking),
            "unlocked" => Some(Self::Unlocked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// logind's `Lock` on our session (`loginctl lock-session`, hypridle).
    LockRequested,
    /// logind's `Unlock` (`loginctl unlock-session`). Deliberately ignored:
    /// an unauthenticated request must never unlock.
    UnlockRequested,
    /// `PrepareForSleep(true)`: logind is about to suspend and is waiting on
    /// our delay inhibitor.
    PrepareForSleep,
    /// `PrepareForSleep(false)`: the machine resumed.
    Resumed,
    /// The lock screen answered, or changed status.
    Ui(UiStatus),
    /// The lock screen stopped answering (crashed, restarting, not started).
    UiLost,
    /// The timer from [`Action::StartGrace`] ran out.
    GraceElapsed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Ask the lock screen to lock. Idempotent on its side. Opaque from the
    /// first frame: used to take a lock back (the user is away) and before
    /// suspend (a frame from mid-fade could be the first shown on resume).
    RequestLock,
    /// The same, for logind's `Lock` while the session is in use: the lock
    /// screen may fade in from the desktop (if configured to). When both
    /// kinds are pending, the opaque one wins.
    RequestLockFromDesktop,
    /// Take a logind `sleep` delay inhibitor.
    TakeInhibitor,
    /// Drop the delay inhibitor, letting a pending suspend proceed.
    ReleaseInhibitor,
    /// Lock the login keyring, and tell the lock screen it now needs the
    /// password. Emitted on `PrepareForSleep`, after the lock request and
    /// before any [`Action::ReleaseInhibitor`]: actions run in order, so the
    /// keyring is locked before the machine may sleep, whether or not the
    /// lock screen is up. Bounded and best effort: a failure must never hold
    /// the sleep up.
    LockKeyring,
    /// Tell the lock screen the machine just resumed, so it reads the wall
    /// clock again: its timers run on the monotonic clock, which stops while
    /// suspended (#396). Emitted on `Resumed` while the lock screen is up
    /// and locked. Best effort: nothing waits for it.
    TellResumed,
    /// Mirror the lock state into logind's `LockedHint`.
    SetLockedHint(bool),
    /// Send [`Event::GraceElapsed`] after [`UNLOCKED_GRACE`].
    StartGrace,
    /// The session is in use, unlocked, for the first time since this daemon
    /// started: start what waits for that (`strata-unlocked.target`).
    /// Emitted at most once per daemon. Starting an active unit does nothing,
    /// so a restarted daemon emitting it again is harmless.
    SessionUnlocked,
}

/// How long a session that came up unlocked must stay that way before it
/// counts as unlocked. Hyprland's start-locked handover locks the lock screen
/// moments after it first reports `Idle` (`strata-lockd lock` polls every
/// 200 ms), and that lock must win: otherwise what waits for an unlock would
/// start, and ask for the keyring, before anyone typed a password.
pub const UNLOCKED_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct Machine {
    /// The session should be locked: set by any lock request or by seeing the
    /// lock screen locked, cleared only by an authenticated unlock.
    want_locked: bool,
    /// Last status the lock screen reported; `None` while it is unreachable.
    ui: Option<UiStatus>,
    /// Whether we asked for the delay inhibitor and have not released it.
    inhibiting: bool,
    /// Between `PrepareForSleep(true)` and `PrepareForSleep(false)`.
    sleeping: bool,
    /// The `LockedHint` we last set, so it is only written on change.
    hint: Option<bool>,
    /// [`Action::SessionUnlocked`] was emitted.
    unlocked_once: bool,
    /// A [`Action::StartGrace`] timer is running.
    grace_running: bool,
    /// Lock the login keyring before every sleep (`--keyring-lock-on-sleep`).
    lock_keyring_on_sleep: bool,
}

impl Machine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Locks the login keyring before every sleep: see [`Action::LockKeyring`].
    pub fn locking_keyring_on_sleep(mut self, on: bool) -> Self {
        self.lock_keyring_on_sleep = on;
        self
    }

    /// Actions to run once at startup. `locked_hint` is logind's current
    /// `LockedHint`: if it is set, a previous lockd (or lock screen) saw the
    /// session locked and nobody has authenticated since, so the lock is
    /// re-requested. A stale hint can only cause an extra lock, never a
    /// missing one.
    pub fn start(&mut self, locked_hint: bool) -> Vec<Action> {
        self.hint = Some(locked_hint);
        self.inhibiting = true;
        let mut actions = vec![Action::TakeInhibitor];
        if locked_hint {
            actions.extend(self.request_lock(false));
        }
        actions
    }

    #[cfg(test)]
    pub fn wants_locked(&self) -> bool {
        self.want_locked
    }

    pub fn handle(&mut self, event: Event) -> Vec<Action> {
        match event {
            Event::LockRequested => {
                let fresh = !self.sleeping;
                self.request_lock(fresh)
            }
            Event::UnlockRequested => Vec::new(),
            Event::PrepareForSleep => {
                self.sleeping = true;
                // A lock still coming up may be one fading in from the
                // desktop (or waiting to): ask again, plainly, which makes
                // the lock screen cover every screen at once. Harmless for
                // any other lock in progress.
                let mut actions = if self.ui == Some(UiStatus::Locking) {
                    self.want_locked = true;
                    vec![Action::RequestLock]
                } else {
                    self.request_lock(false)
                };
                if self.lock_keyring_on_sleep {
                    actions.push(Action::LockKeyring);
                }
                actions.extend(self.release_if_secure());
                actions
            }
            Event::Resumed => {
                self.sleeping = false;
                let mut actions = Vec::new();
                if matches!(
                    self.ui,
                    Some(UiStatus::Locking | UiStatus::Locked | UiStatus::Unlocking)
                ) {
                    actions.push(Action::TellResumed);
                }
                if !self.inhibiting {
                    self.inhibiting = true;
                    actions.push(Action::TakeInhibitor);
                }
                actions
            }
            Event::GraceElapsed => {
                self.grace_running = false;
                // Still unlocked and no lock pending: nothing is going to
                // lock this session at startup.
                match self.ui {
                    Some(UiStatus::Idle | UiStatus::Unlocked) if !self.want_locked => {
                        self.mark_unlocked()
                    }
                    _ => Vec::new(),
                }
            }
            Event::UiLost => {
                // The compositor keeps the session locked when a lock client
                // dies, so nothing changes until the lock screen is back and
                // reports `Idle`, which re-requests the lock.
                self.ui = None;
                Vec::new()
            }
            // `lock()`'s reply and the `statusChanged` stream are separate
            // `quickshell ipc` processes, so the reply ("locking") can arrive
            // after the stream already said "locked", e.g. when every output
            // is off and the compositor confirms the lock at once. The lock
            // screen never goes from locked back to locking (a restart passes
            // through `UiLost`), so such a report is stale: keeping it would
            // hold the sleep inhibitor until logind's timeout.
            Event::Ui(UiStatus::Locking) if self.ui == Some(UiStatus::Locked) => Vec::new(),
            Event::Ui(status) => {
                self.ui = Some(status);
                self.on_status(status)
            }
        }
    }

    fn on_status(&mut self, status: UiStatus) -> Vec<Action> {
        match status {
            // A fresh instance, or a refused lock: if the session should be
            // locked, ask again. This is the crash-restore path.
            UiStatus::Idle => {
                if self.want_locked {
                    vec![Action::RequestLock]
                } else if self.unlocked_once || self.grace_running {
                    Vec::new()
                } else {
                    // Unlocked, but perhaps only until the start-locked
                    // handover's lock arrives: wait before believing it.
                    self.grace_running = true;
                    vec![Action::StartGrace]
                }
            }
            // Locks we did not ask for (the start-locked handover, a lockd
            // restart) still count.
            UiStatus::Locking => {
                self.want_locked = true;
                Vec::new()
            }
            UiStatus::Locked => {
                self.want_locked = true;
                let mut actions = self.set_hint(true);
                actions.extend(self.release_if_secure());
                actions
            }
            // Not secure (release_if_secure wants Locked), so a pending
            // suspend keeps waiting. If one is already pending, call the
            // unlock off: lock() cancels it and the status goes back to
            // Locked, which lets the suspend go ahead.
            UiStatus::Unlocking => {
                self.want_locked = true;
                if self.sleeping {
                    vec![Action::RequestLock]
                } else {
                    Vec::new()
                }
            }
            UiStatus::Unlocked => {
                if self.sleeping {
                    // Authenticated in the moment between PrepareForSleep and
                    // the suspend: the machine still must not sleep unlocked.
                    vec![Action::RequestLock]
                } else {
                    self.want_locked = false;
                    let mut actions = self.set_hint(false);
                    actions.extend(self.mark_unlocked());
                    actions
                }
            }
        }
    }

    /// `from_desktop`: the session is in use and the lock is fresh (see
    /// [`Action::RequestLockFromDesktop`]).
    fn request_lock(&mut self, from_desktop: bool) -> Vec<Action> {
        // Already wanted and not taken: the lock screen came back from a
        // crash, or not up yet. Opaque either way.
        let restoring = self.want_locked;
        self.want_locked = true;
        match self.ui {
            // Not reachable yet: the request is made when it reports `Idle`,
            // as a restore (opaque).
            None => Vec::new(),
            Some(UiStatus::Locking | UiStatus::Locked) => Vec::new(),
            // About to unlock: the request wins and calls that off.
            Some(UiStatus::Unlocking) => vec![Action::RequestLock],
            Some(UiStatus::Idle | UiStatus::Unlocked) if from_desktop && !restoring => {
                vec![Action::RequestLockFromDesktop]
            }
            Some(UiStatus::Idle | UiStatus::Unlocked) => vec![Action::RequestLock],
        }
    }

    fn mark_unlocked(&mut self) -> Vec<Action> {
        if self.unlocked_once {
            Vec::new()
        } else {
            self.unlocked_once = true;
            vec![Action::SessionUnlocked]
        }
    }

    /// Releases the inhibitor once a pending suspend can safely go ahead.
    fn release_if_secure(&mut self) -> Vec<Action> {
        if self.sleeping && self.inhibiting && self.ui == Some(UiStatus::Locked) {
            self.inhibiting = false;
            vec![Action::ReleaseInhibitor]
        } else {
            Vec::new()
        }
    }

    fn set_hint(&mut self, hint: bool) -> Vec<Action> {
        if self.hint == Some(hint) {
            Vec::new()
        } else {
            self.hint = Some(hint);
            vec![Action::SetLockedHint(hint)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    use Event::*;
    use UiStatus::*;

    fn started(hint: bool) -> Machine {
        let mut machine = Machine::new();
        machine.start(hint);
        machine
    }

    #[test]
    fn parses_status() {
        assert_eq!(UiStatus::parse("locked\n"), Some(Locked));
        assert_eq!(UiStatus::parse("idle"), Some(Idle));
        assert_eq!(UiStatus::parse("unlocked"), Some(Unlocked));
        assert_eq!(UiStatus::parse("locking"), Some(Locking));
        assert_eq!(UiStatus::parse("unlocking"), Some(Unlocking));
        assert_eq!(UiStatus::parse(""), None);
        assert_eq!(UiStatus::parse("LOCKED"), None);
    }

    #[test]
    fn start_takes_inhibitor_and_honours_hint() {
        let mut machine = Machine::new();
        assert_eq!(machine.start(false), vec![TakeInhibitor]);
        assert!(!machine.wants_locked());

        let mut machine = Machine::new();
        assert_eq!(machine.start(true), vec![TakeInhibitor]);
        assert!(machine.wants_locked());
        // The UI was not reachable at startup; once it is, it gets locked.
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn lock_signal_locks() {
        let mut machine = started(false);
        assert_eq!(machine.handle(Ui(Idle)), vec![StartGrace]);
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        assert_eq!(machine.handle(Ui(Locked)), vec![SetLockedHint(true)]);
    }

    #[test]
    fn double_lock_is_a_no_op() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        machine.handle(Ui(Locking));
        assert_eq!(machine.handle(LockRequested), vec![]);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(LockRequested), vec![]);
    }

    #[test]
    fn lock_before_ui_is_up_is_deferred() {
        let mut machine = started(false);
        assert_eq!(machine.handle(LockRequested), vec![]);
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn unlock_signal_is_ignored() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(UnlockRequested), vec![]);
        assert!(machine.wants_locked());
    }

    #[test]
    fn authenticated_unlock_clears_hint() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(
            machine.handle(Ui(Unlocked)),
            vec![SetLockedHint(false), SessionUnlocked]
        );
        assert!(!machine.wants_locked());
        // A later lock works again.
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
    }

    #[test]
    fn crashed_lock_screen_takes_the_lock_back() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));

        // The instance dies: nothing to do while it is gone (the compositor
        // keeps the session locked).
        assert_eq!(machine.handle(UiLost), vec![]);
        assert!(machine.wants_locked());
        // It comes back unlocked, without anyone authenticating: relock.
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn refused_lock_is_retried() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locking));
        // The compositor refused (`finished`): the instance falls back to idle.
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn lock_we_did_not_request_is_adopted() {
        // Start-locked handover: the lock command locks the UI directly.
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        assert!(machine.wants_locked());
        machine.handle(UiLost);
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn lockd_restart_while_locked_adopts_the_lock() {
        let mut machine = started(true);
        // The hint is already set, so it is not written again.
        assert_eq!(machine.handle(Ui(Locked)), vec![]);
        assert!(machine.wants_locked());
    }

    #[test]
    fn sleep_waits_for_the_lock_surface() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(PrepareForSleep), vec![RequestLock]);
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        assert_eq!(
            machine.handle(Ui(Locked)),
            vec![SetLockedHint(true), ReleaseInhibitor]
        );
        assert_eq!(machine.handle(Resumed), vec![TellResumed, TakeInhibitor]);
    }

    #[test]
    fn stale_locking_reply_does_not_undo_locked() {
        // The stream reports "locked" before the lock() call's own "locking"
        // reply is read; suspend must still go ahead once secure.
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        assert_eq!(machine.handle(Ui(Locked)), vec![SetLockedHint(true)]);
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        assert_eq!(machine.handle(PrepareForSleep), vec![ReleaseInhibitor]);
    }

    #[test]
    fn sleep_while_already_locked_releases_at_once() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(PrepareForSleep), vec![ReleaseInhibitor]);
        assert_eq!(machine.handle(Resumed), vec![TellResumed, TakeInhibitor]);
    }

    #[test]
    fn resume_without_a_lock_screen_up_tells_nobody() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        // The sleep's lock was asked for but never came up.
        assert_eq!(machine.handle(PrepareForSleep), vec![RequestLock]);
        assert!(!machine.handle(Resumed).contains(&TellResumed));
    }

    fn locking_keyring(hint: bool) -> Machine {
        let mut machine = Machine::new().locking_keyring_on_sleep(true);
        machine.start(hint);
        machine
    }

    #[test]
    fn sleep_locks_the_keyring_before_the_screen_is_secure() {
        let mut machine = locking_keyring(false);
        machine.handle(Ui(Idle));
        assert_eq!(
            machine.handle(PrepareForSleep),
            vec![RequestLock, LockKeyring]
        );
        // Released once secure, and the keyring is not locked twice.
        assert_eq!(
            machine.handle(Ui(Locked)),
            vec![SetLockedHint(true), ReleaseInhibitor]
        );
        assert_eq!(machine.handle(Resumed), vec![TellResumed, TakeInhibitor]);
        // Every sleep locks it again: it was unlocked by the password since.
        machine.handle(Ui(Unlocked));
        assert_eq!(
            machine.handle(PrepareForSleep),
            vec![RequestLock, LockKeyring]
        );
    }

    #[test]
    fn sleep_while_locked_locks_the_keyring_before_releasing() {
        let mut machine = locking_keyring(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        // Actions run in order: the keyring is locked before the release.
        assert_eq!(
            machine.handle(PrepareForSleep),
            vec![LockKeyring, ReleaseInhibitor]
        );
    }

    #[test]
    fn sleep_without_ui_still_locks_the_keyring() {
        let mut machine = locking_keyring(false);
        assert_eq!(machine.handle(PrepareForSleep), vec![LockKeyring]);
    }

    #[test]
    fn keyring_is_not_locked_unless_asked() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert!(!machine.handle(PrepareForSleep).contains(&LockKeyring));
        assert!(!machine.handle(LockRequested).contains(&LockKeyring));
    }

    #[test]
    fn screen_lock_does_not_lock_the_keyring() {
        let mut machine = locking_keyring(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        assert_eq!(machine.handle(Ui(Locked)), vec![SetLockedHint(true)]);
    }

    #[test]
    fn sleep_without_ui_keeps_the_inhibitor() {
        // logind's InhibitDelayMaxSec bounds the wait; we never release early.
        let mut machine = started(false);
        assert_eq!(machine.handle(PrepareForSleep), vec![]);
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
        assert_eq!(
            machine.handle(Ui(Locked)),
            vec![SetLockedHint(true), ReleaseInhibitor]
        );
    }

    #[test]
    fn unlock_during_sleep_relocks() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(PrepareForSleep);
        machine.handle(Ui(Locking));
        assert_eq!(machine.handle(Ui(Unlocked)), vec![RequestLock]);
        assert!(machine.wants_locked());
    }

    #[test]
    fn resume_without_release_keeps_the_inhibitor() {
        // logind gave up waiting and slept anyway; we still hold it.
        let mut machine = started(false);
        machine.handle(PrepareForSleep);
        assert_eq!(machine.handle(Resumed), vec![]);
    }

    #[test]
    fn start_locked_handover_waits_for_the_password() {
        // Hyprland's --locked-cmd locks just after the fresh lock screen
        // reports idle; the grace period must not count that as unlocked.
        let mut machine = started(false);
        assert_eq!(machine.handle(Ui(Idle)), vec![StartGrace]);
        machine.handle(Ui(Locking));
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(GraceElapsed), vec![]);
        assert_eq!(
            machine.handle(Ui(Unlocked)),
            vec![SetLockedHint(false), SessionUnlocked]
        );
    }

    #[test]
    fn session_that_starts_unlocked_counts_after_the_grace() {
        let mut machine = started(false);
        assert_eq!(machine.handle(Ui(Idle)), vec![StartGrace]);
        // Reported again (a reconnect): one timer is enough.
        assert_eq!(machine.handle(Ui(Idle)), vec![]);
        assert_eq!(machine.handle(GraceElapsed), vec![SessionUnlocked]);
        // Only ever once.
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(Ui(Unlocked)), vec![SetLockedHint(false)]);
        machine.handle(UiLost);
        assert_eq!(machine.handle(Ui(Idle)), vec![]);
    }

    #[test]
    fn lock_requested_during_the_grace_wins() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        assert_eq!(machine.handle(GraceElapsed), vec![]);
    }

    #[test]
    fn lock_screen_lost_during_the_grace_starts_it_again() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(UiLost);
        assert_eq!(machine.handle(GraceElapsed), vec![]);
        assert_eq!(machine.handle(Ui(Idle)), vec![StartGrace]);
    }

    #[test]
    fn lockd_restart_while_locked_waits_for_the_unlock() {
        let mut machine = started(true);
        assert_eq!(machine.handle(Ui(Locked)), vec![]);
        assert_eq!(
            machine.handle(Ui(Unlocked)),
            vec![SetLockedHint(false), SessionUnlocked]
        );
    }

    #[test]
    fn only_a_fresh_lock_may_fade_from_the_desktop() {
        // logind's Lock while in use: from the desktop.
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);

        // Before suspend, and a Lock that arrives during it: opaque.
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(PrepareForSleep), vec![RequestLock]);
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(PrepareForSleep);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLock]);

        // Taking the lock back after a crash, or at startup: opaque.
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        machine.handle(UiLost);
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
        assert_eq!(machine.handle(LockRequested), vec![RequestLock]);
        let mut machine = started(true);
        assert_eq!(machine.handle(Ui(Idle)), vec![RequestLock]);
    }

    #[test]
    fn suspend_during_a_lock_coming_up_asks_for_an_opaque_one() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        assert_eq!(machine.handle(LockRequested), vec![RequestLockFromDesktop]);
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        // Not secure yet: the inhibitor is kept, and the lock asked opaque.
        assert_eq!(machine.handle(PrepareForSleep), vec![RequestLock]);
        assert_eq!(
            machine.handle(Ui(Locked)),
            vec![SetLockedHint(true), ReleaseInhibitor]
        );
    }

    #[test]
    fn suspend_during_the_unlock_fade_calls_it_off() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(Ui(Unlocking)), vec![]);
        // Not secure: the inhibitor is kept, and the unlock is called off.
        assert_eq!(machine.handle(PrepareForSleep), vec![RequestLock]);
        // lock() cancelled it. The lock screen says "locking" while the
        // covered frame reaches the screen, then "locked": only then may
        // the suspend proceed.
        assert_eq!(machine.handle(Ui(Locking)), vec![]);
        assert_eq!(machine.handle(Ui(Locked)), vec![ReleaseInhibitor]);
    }

    #[test]
    fn unlocking_reported_after_prepare_for_sleep_is_called_off() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(PrepareForSleep), vec![ReleaseInhibitor]);
        assert_eq!(machine.handle(Ui(Unlocking)), vec![RequestLock]);
        assert!(machine.wants_locked());
    }

    #[test]
    fn lock_during_the_unlock_fade_calls_it_off() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(LockRequested);
        machine.handle(Ui(Locked));
        machine.handle(Ui(Unlocking));
        assert_eq!(machine.handle(LockRequested), vec![RequestLock]);
        // Or it completes: an ordinary authenticated unlock.
        assert_eq!(
            machine.handle(Ui(Unlocked)),
            vec![SetLockedHint(false), SessionUnlocked]
        );
    }

    #[test]
    fn unlock_during_sleep_does_not_count() {
        let mut machine = started(false);
        machine.handle(Ui(Idle));
        machine.handle(PrepareForSleep);
        machine.handle(Ui(Locked));
        assert_eq!(machine.handle(Ui(Unlocked)), vec![RequestLock]);
        assert_eq!(machine.handle(GraceElapsed), vec![]);
    }
}

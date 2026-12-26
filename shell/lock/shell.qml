// strata's lock screen: its own Quickshell instance (strata-lock.service),
// separate from the main UI so a bug there cannot take the lock down with it.
//
// Security rules this file exists to keep:
//
// - The only code path that unlocks is `finishUnlock()`. Its only caller is
//   UnlockSequence's `finished`, which follows only a begin() from
//   `unlockAuthenticated()`, whose only caller is Auth's `authenticated`
//   signal, emitted for PamResult.Success and nothing else.
// - The unlock waits a fixed, short time after authentication so the
//   surfaces can fade out (UnlockSequence). For that wait Auth is held (no
//   input, no second attempt) and the status says "unlocking": still
//   locked, but strata-lockd will not let a suspend go ahead on it, and a
//   lock request during it calls the unlock off, so the password is needed
//   again. The wait is a timer, never an animation, so nothing drawn can
//   delay or hasten the unlock.
// - There is no unlock over IPC. The `lock` IPC target can lock, report
//   status, turn fingerprint unlock off or back on (setPasswordRequired),
//   and say the machine resumed (resumed: the clock reads the time again),
//   nothing more. Back on is never more than LockConfig.fingerprint allows.
//   The `osd` target (LockOsd.qml) only shows a volume or brightness level.
// - Crashing never unlocks. ext-session-lock keeps the session locked when
//   this process dies, and Quickshell's WlSessionLock deliberately does not
//   unlock when destroyed. strata-lockd sees the restarted instance report
//   "idle" and tells it to lock again, which Hyprland allows with
//   misc:allow_session_lock_restore.
//
// Never show notification or agent *content* here; the footer is counts only
// (see Counts.qml). The one exception is the agenda, and only when the user
// turned it on (programs.strata.lock.agenda; Agenda.qml), at the level they
// chose. The volume and brightness pill (LockOsd.qml) shows a
// level and nothing else.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick

ShellRoot {
    id: root

    // Set by an authenticated unlock, cleared by the next lock. It is what
    // tells "the user is back" apart from "this instance just started" or
    // "the compositor refused the lock", which all leave `locked` false.
    property bool authenticatedUnlock: false

    // sessionLock's `locked` and `secure`, copied by sync() rather than
    // bound. Quickshell 0.3.2's WlSessionLock never emits lockStateChanged
    // when it unlocks (it checks isLocked() after clearing the lock), and the
    // secureStateChanged it does emit fires mid-unlock, while `locked` still
    // reads true. A binding would therefore stick at "locking" after the
    // first unlock: strata-lockd would treat every later lock request as
    // already in progress and never clear LockedHint, which also keeps
    // strata-core suppressing toasts.
    property bool locked: false
    property bool secure: false

    // True for the first moments of a lock strata-lockd asked for with
    // lockFromDesktop() (and LockConfig.desktopFade on): surfaces created
    // then fade in from the live desktop. Every other surface starts opaque:
    // one for a screen connected while locked, and every one of a lock taken
    // back after a crash or before suspend (plain lock()).
    property bool fromDesktop: false


    // Set by finishUnlock() just before the surfaces go, cleared by the next
    // engage() before it locks. Keeps the surfaces faded out once
    // UnlockSequence clears `unlocking`, so none can fade back in over the
    // desktop in the moment before Quickshell destroys it.
    property bool fadedOut: false

    // How many resumes strata-lockd has reported (resumed()). Each surface
    // reads the wall clock again when it changes: Qt's timers run on the
    // monotonic clock, which stands still while suspended, so the lock clock
    // would otherwise show the time the lid was shut until its next minute
    // timer ran out (#396).
    property int wakes: 0

    // idle | locking | locked | unlocking | unlocked, as strata-lockd reads
    // it.
    //
    // "locked" only once every surface is opaque: while a lock fades in from
    // the desktop it stays "locking", so a suspend that comes straight after
    // the lock waits for the fade rather than resuming on a half-covered
    // desktop. fromDesktop outlasts each surface's fade-in watchdog.
    readonly property string status: {
        if (locked) {
            if (unlockSequence.unlocking)
                return "unlocking";
            return secure && !fromDesktop && !covering.running ? "locked" : "locking";
        }
        return authenticatedUnlock ? "unlocked" : "idle";
    }

    // Reading the properties calls WlSessionLock's getters, so this is
    // current whenever it runs outside one of sessionLock's own signals.
    function sync(): void {
        locked = sessionLock.locked;
        secure = sessionLock.secure;
    }

    function engage(desktop: bool): void {
        // A lock request during the unlock's fade-out wins: the unlock is
        // called off, and Auth is password-only for the rest of the lock.
        if (unlockSequence.unlocking) {
            unlockSequence.cancel();
            // The surfaces cover the desktop again (LockSurface.stay()); let
            // that reach the screen before reporting "locked".
            covering.restart();
        }
        if (sessionLock.locked) {
            // A plain lock() during a fade-in from the desktop (strata-lockd,
            // for a suspend): cover every screen now.
            if (!desktop && fromDesktop) {
                freshLock.stop();
                fromDesktop = false;
                covering.restart();
            }
            return;
        }
        lockNow(desktop && LockConfig.desktopFade && !LockConfig.safeMode);
    }

    function lockNow(desktop: bool): void {
        // Before locking, so the surfaces it creates see them.
        fadedOut = false;
        fromDesktop = desktop;
        if (fromDesktop)
            freshLock.restart();
        sessionLock.locked = true;
        // Synchronous, so lock()'s reply already says "locking".
        sync();
        // Cleared after locking, not before, so status goes straight from
        // "unlocked" to "locking" with no "idle" in between for strata-lockd
        // to answer with a second lock request.
        authenticatedUnlock = false;
    }

    // Auth's `authenticated` only. Starts the fade-out; the unlock itself
    // is finishUnlock(), once it is done.
    function unlockAuthenticated(): void {
        if (!sessionLock.locked)
            return;
        unlockSequence.begin();
    }

    // UnlockSequence's `finished` only (see the header). If the compositor
    // ended the lock during the wait there is nothing left to unlock.
    function finishUnlock(): void {
        if (!sessionLock.locked)
            return;
        authenticatedUnlock = true;
        fadedOut = true;
        sessionLock.locked = false;
        sync();
    }

    onStatusChanged: {
        console.info("lock status:", status);
        ipc.statusChanged(status);
    }

    WlSessionLock {
        id: sessionLock

        // Deferred: these can fire from inside an unlock, before `locked`
        // reads false (see `locked` above). By the time callLater runs, the
        // unlock has finished. This also covers the compositor confirming a
        // lock (secure) and refusing one (`finished`, which unlocks).
        onLockStateChanged: Qt.callLater(root.sync)
        onSecureStateChanged: Qt.callLater(root.sync)

        // Kept trivially instantiable: if this component ever failed to
        // create a WlSessionLockSurface for a newly connected screen while
        // locked, Quickshell would abort the lock. Everything that can go
        // wrong lives inside LockSurface's content instead.
        LockSurface {
            auth: authentication
            osd: lockOsd.item
            leaving: unlockSequence.fading || root.fadedOut
            fromDesktop: root.fromDesktop
            wakes: root.wakes
        }
    }


    // A fade cut short (see engage()), in or out, has made every veil
    // opaque, but only as a property: "locked" waits a few frames for that
    // to reach the screen, so a suspend does not freeze on the frame
    // before it.
    Timer {
        id: covering

        interval: 100
    }


    // How long the fade-out gets before the session unlocks: the surfaces'
    // content fade (motionFast; with the desktop fade, the background's
    // motionNormal) and a few frames for the last one to reach the screen.
    UnlockSequence {
        id: unlockSequence

        delay: LockConfig.safeMode ? 0 : LockConfig.desktopFade ? Theme.motionNormal + 30 : Theme.motionFast + 50
        onFinished: root.finishUnlock()
    }

    // Long enough for WlSessionLock to create the lock's own surfaces and
    // for their fade-in and its watchdog (motionNormal + 100) to finish. A
    // screen connected after this is not part of the fade-in. When it ends
    // the status becomes "locked".
    Timer {
        id: freshLock

        interval: 500
        onTriggered: root.fromDesktop = false
    }

    // The volume and brightness pill's state and its `osd` IPC target
    // (#276). A Loader, like the footer status: it needs PipeWire and the
    // Hyprland module, and a lock without it is still a lock. Left out in
    // safe mode.
    Loader {
        id: lockOsd

        source: LockConfig.safeMode ? "" : "LockOsd.qml"
        onLoaded: item.locked = Qt.binding(() => root.locked)
    }

    Auth {
        id: authentication

        active: root.locked
        // The attempt has succeeded: no input and no other attempt before
        // the session unlocks. Held rather than inactive: a cancelled unlock
        // leaves Auth password-only for the rest of the lock.
        held: unlockSequence.unlocking
        onAuthenticated: root.unlockAuthenticated()
    }

    IpcHandler {
        id: ipc

        target: "lock"

        // Lock now. Does nothing if already locked. Returns the status
        // right after, because `quickshell ipc` exits 0 even when a call
        // fails: a status on stdout is how callers know it arrived.
        function lock(): string {
            root.engage(false);
            return root.status;
        }

        // The same, for a lock taken while the session is in use (logind's
        // Lock): with LockConfig.desktopFade the surfaces fade in from the
        // desktop. strata-lockd uses plain lock() to take a lock back after
        // a crash and before suspend, which must never show the desktop.
        function lockFromDesktop(): string {
            root.engage(true);
            return root.status;
        }

        function getStatus(): string {
            return root.status;
        }

        // strata-lockd: whether the login keyring is locked, so that only
        // the password (which unlocks it too) may unlock. Returns the status
        // for the same reason lock() does.
        function setPasswordRequired(required: bool): string {
            authentication.setPasswordRequired(required);
            return root.status;
        }

        // strata-lockd, on logind's PrepareForSleep(false): the machine
        // just woke. Returns the status for the same reason lock() does.
        function resumed(): string {
            root.wakes += 1;
            return root.status;
        }

        signal statusChanged(status: string)
    }
}

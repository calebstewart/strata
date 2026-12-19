// strata's lock screen: its own Quickshell instance (strata-lock.service),
// separate from the main UI so a bug there cannot take the lock down with it.
//
// Security rules this file exists to keep:
//
// - The only code path that unlocks is `unlockAuthenticated()`, and the only
//   caller is Auth's `authenticated` signal, emitted for PamResult.Success and
//   nothing else.
// - There is no unlock over IPC. The `lock` IPC target can lock, report
//   status, and turn fingerprint unlock off or back on (setPasswordRequired),
//   nothing more. Back on is never more than LockConfig.fingerprint allows.
// - Crashing never unlocks. ext-session-lock keeps the session locked when
//   this process dies, and Quickshell's WlSessionLock deliberately does not
//   unlock when destroyed. strata-lockd sees the restarted instance report
//   "idle" and tells it to lock again, which Hyprland allows with
//   misc:allow_session_lock_restore.
//
// Never show notification or agent *content* here; the footer is counts only
// (see Counts.qml).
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

    // idle | locking | locked | unlocked, as strata-lockd reads it.
    readonly property string status: {
        if (locked)
            return secure ? "locked" : "locking";
        return authenticatedUnlock ? "unlocked" : "idle";
    }

    // Reading the properties calls WlSessionLock's getters, so this is
    // current whenever it runs outside one of sessionLock's own signals.
    function sync(): void {
        locked = sessionLock.locked;
        secure = sessionLock.secure;
    }

    function engage(): void {
        if (sessionLock.locked)
            return;
        sessionLock.locked = true;
        // Synchronous, so lock()'s reply already says "locking".
        sync();
        // Cleared after locking, not before, so status goes straight from
        // "unlocked" to "locking" with no "idle" in between for strata-lockd
        // to answer with a second lock request.
        authenticatedUnlock = false;
    }

    function unlockAuthenticated(): void {
        if (!sessionLock.locked)
            return;
        authenticatedUnlock = true;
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
        }
    }

    Auth {
        id: authentication

        active: root.locked
        onAuthenticated: root.unlockAuthenticated()
    }

    IpcHandler {
        id: ipc

        target: "lock"

        // Lock now. Does nothing if already locked. Returns the status
        // right after, because `quickshell ipc` exits 0 even when a call
        // fails: a status on stdout is how callers know it arrived.
        function lock(): string {
            root.engage();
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

        signal statusChanged(status: string)
    }
}

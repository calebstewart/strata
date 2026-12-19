// strata's lock screen: its own Quickshell instance (strata-lock.service),
// separate from the main UI so a bug there cannot take the lock down with it.
//
// Security rules this file exists to keep:
//
// - The only code path that unlocks is `unlockAuthenticated()`, and the only
//   caller is Auth's `authenticated` signal, emitted for PamResult.Success and
//   nothing else.
// - There is no unlock over IPC. The `lock` IPC target can lock and report
//   status, nothing more.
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

    // idle | locking | locked | unlocked, as strata-lockd reads it.
    readonly property string status: {
        if (sessionLock.locked)
            return sessionLock.secure ? "locked" : "locking";
        return authenticatedUnlock ? "unlocked" : "idle";
    }

    function engage(): void {
        if (sessionLock.locked)
            return;
        authenticatedUnlock = false;
        sessionLock.locked = true;
    }

    function unlockAuthenticated(): void {
        if (!sessionLock.locked)
            return;
        authenticatedUnlock = true;
        sessionLock.locked = false;
    }

    onStatusChanged: {
        console.info("lock status:", status);
        ipc.statusChanged(status);
    }

    WlSessionLock {
        id: sessionLock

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

        active: sessionLock.locked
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

        signal statusChanged(status: string)
    }
}

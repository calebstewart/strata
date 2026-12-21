// Hyprland's misc:session_lock_xray, which draws the workspaces under the
// lock surface. The desktop fade needs it, and it is on only while a fade
// runs: shell.qml binds `want` to exactly that. Anywhere else it would show
// the desktop wherever the lock has no opaque surface (a crashed lock
// screen, a screen connected while locked).
//
// LockConfig.xrayCommand (nix/hm/lock.nix) takes on|off and exits 0 only on
// Hyprland's "ok". `on` is true only once Hyprland has said so; a fade that
// needs it waits for it, and does without (opaque) if it never comes. Every
// start turns it off first, in case this process died with it on.
import Quickshell.Io
import QtQuick

QtObject {
    id: root

    readonly property bool available: LockConfig.xrayCommand.length > 0

    // What shell.qml wants now.
    property bool want: false
    // Hyprland confirmed xray is on. Cleared as soon as it is asked off, so
    // nothing relies on it while it goes.
    property bool on: false

    // The value the last finished run set, or null if unknown.
    property var applied: null

    function apply(): void {
        retryOff.stop();
        if (!available || process.running || applied === want)
            return;
        if (!want)
            on = false;
        process.target = want;
        process.command = [LockConfig.xrayCommand, want ? "on" : "off"];
        process.running = true;
    }

    onWantChanged: apply()
    Component.onCompleted: apply()

    property Timer retryOff: Timer {
        interval: 2000
        onTriggered: {
            if (!root.want)
                root.apply();
        }
    }

    property Process process: Process {
        property bool target: false

        onExited: exitCode => {
            if (exitCode === 0) {
                root.applied = target;
                root.on = target && root.want;
                // Asked something else while this ran.
                root.apply();
                return;
            }
            console.warn("lock: could not turn session_lock_xray", target ? "on" : "off");
            root.applied = null;
            root.on = false;
            // A failed "on" is not retried: the fade waiting for it gives up
            // (opaque). It is still turned off if no longer wanted, since it
            // may have half worked. A failed "off" is retried until it
            // works: xray left on is what this file exists to prevent.
            if (target && !root.want)
                root.apply();
            else if (!target)
                retryOff.restart();
        }
    }
}

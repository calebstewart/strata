// The wait between an authenticated unlock and the real one, so the lock
// surfaces can fade their content out first (shell.qml).
//
// It decides only *when*: `finished` is what shell.qml unlocks on, and only
// begin() starts the wait, which shell.qml calls only from Auth's
// `authenticated`. The wait is a plain Timer, independent of every
// animation: an animation that stalls or errors can neither hold the unlock
// back nor bring it forward.
//
// Plain QtQuick and no Theme, so nix/tests/lock-unlock.nix can run it
// offscreen.
import QtQuick

QtObject {
    id: root

    // How long the fade gets, in ms. 0 or less unlocks inside begin()
    // (safe mode).
    property int delay: 0

    // Whether the fade may start. shell.qml holds it false until Hyprland
    // draws the desktop under the lock (Xray.qml), for the desktop fade.
    property bool gate: true
    // How long to wait for `gate` before fading anyway. The surfaces then
    // keep the veil opaque, and the desktop comes back in one frame.
    property int gateTimeout: 300

    // From begin() until the unlock has happened (or cancel()). While it is
    // true, shell.qml holds Auth (no input, no PAM) and reports
    // "unlocking". Cleared only after `finished` has run, so Auth is never
    // released between the two.
    property bool unlocking: false
    // The fade, and its clock, have started: what the surfaces follow.
    property bool fading: false

    signal finished

    // Starts the wait. Does nothing if one is already running, so a second
    // `authenticated` cannot unlock twice or restart the clock.
    function begin(): void {
        if (unlocking)
            return;
        unlocking = true;
        if (delay <= 0)
            finish();
        else if (gate)
            fade();
        else
            gateTimer.restart();
    }

    // Abandons the wait without unlocking: a lock request arrived during it.
    function cancel(): void {
        gateTimer.stop();
        timer.stop();
        fading = false;
        unlocking = false;
    }

    function fade(): void {
        gateTimer.stop();
        if (!unlocking || fading)
            return;
        fading = true;
        timer.restart();
    }

    function finish(): void {
        gateTimer.stop();
        timer.stop();
        if (!unlocking)
            return;
        finished();
        fading = false;
        unlocking = false;
    }

    onGateChanged: {
        if (gate && unlocking)
            fade();
    }

    property Timer gateTimer: Timer {
        interval: Math.max(1, root.gateTimeout)
        onTriggered: root.fade()
    }

    property Timer timer: Timer {
        interval: Math.max(1, root.delay)
        onTriggered: root.finish()
    }
}

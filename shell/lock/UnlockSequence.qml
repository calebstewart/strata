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

    // How long to wait, in ms. 0 or less unlocks inside begin() (safe mode).
    property int delay: 0

    // From begin() until the unlock has happened (or cancel()). While it is
    // true, shell.qml keeps Auth inactive (no input, no PAM) and the surfaces
    // fade out. Cleared only after `finished` has run, so Auth never comes
    // back on between the two.
    property bool unlocking: false

    signal finished

    // Starts the wait. Does nothing if one is already running, so a second
    // `authenticated` cannot unlock twice or restart the clock.
    function begin(): void {
        if (unlocking)
            return;
        unlocking = true;
        if (delay > 0)
            timer.restart();
        else
            finish();
    }

    // Abandons the wait without unlocking: a lock request arrived during it.
    function cancel(): void {
        timer.stop();
        unlocking = false;
    }

    function finish(): void {
        timer.stop();
        if (!unlocking)
            return;
        finished();
        unlocking = false;
    }

    property Timer timer: Timer {
        interval: Math.max(1, root.delay)
        onTriggered: root.finish()
    }
}

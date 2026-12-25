// When the overlay is up: the hold delay, the drag grace, the pinned state and
// the safety timeout. Overlay.qml feeds it the held key (press/release), the
// IPC calls and focus changes; OverlayWindow and its tiles feed it the
// pointer. It is plain QtQuick so the tests can drive it offscreen
// (nix/tests/overlay-state.qml).
//
// Unpinned (the held-key glance): the shade shows once the key has been held
// for `holdDelay` (on the press itself at 0) and hides on release. Releasing the key while a pointer
// button is down on the shade (a tile reports it with `pointerPressed`) keeps
// it up until the button is released, then hides it, unless the key was held
// again meanwhile. Any use of a tile (`interact`) restarts the `maxVisible`
// safety timeout.
//
// Pinned (a tile's list is open, `pin`): releasing or pressing the key does
// nothing, and there is no safety timeout. Only `close` ends it: Escape,
// losing keyboard focus, a focus or workspace change, or the `close` IPC
// call. There is no unpin: collapsing a list keeps the shade pinned, and
// handing the keyboard back while the shade stays up would itself move
// Hyprland's focus and hide it.
import QtQuick

QtObject {
    id: state

    property bool shown: false
    property bool pinned: false
    // A pointer button is down on the shade (a tile's drag or click).
    property bool pointerDown: false
    // The key was released while `pointerDown`: hide once it comes up.
    property bool releasePending: false

    // ms the key is held before the shade shows (programs.strata.overlay.
    // holdDelay). 0 shows it on the press, with no timer tick in between; a
    // delay keeps a quick chord on the key from flashing it.
    property int holdDelay: 0
    // A release that never arrives (for instance a missed key-up during a
    // lock) must not leave the overlay stuck on screen.
    property int maxVisible: 20000

    // Just before `shown` turns true, so the host can note the time and
    // screen.
    signal showing

    // The held key went down (the global shortcut or the `press` IPC call).
    function press() {
        releasePending = false;
        if (shown)
            return;
        if (holdDelay > 0)
            holdTimer.restart();
        else
            show();
    }

    // The held key came up.
    function release() {
        holdTimer.stop();
        if (!shown || pinned)
            return;
        if (pointerDown) {
            releasePending = true;
            return;
        }
        hide();
    }

    function show() {
        holdTimer.stop();
        if (shown)
            return;
        showing();
        shown = true;
    }

    function hide() {
        pinned = false;
        pointerDown = false;
        releasePending = false;
        if (!shown)
            return;
        shown = false;
    }

    // Close whatever the state: Escape, focus loss, the `close` IPC call.
    function close() {
        holdTimer.stop();
        hide();
    }

    function toggle() {
        if (shown)
            hide();
        else
            show();
    }

    // A tile's list opened.
    function pin() {
        if (!shown)
            return;
        pinned = true;
        releasePending = false;
    }

    // A tile was used: restart the safety timeout.
    function interact() {
        if (shown && !pinned)
            safetyTimer.restart();
    }

    function pointerPressed() {
        if (!shown)
            return;
        pointerDown = true;
        interact();
    }

    function pointerReleased() {
        if (!pointerDown)
            return;
        pointerDown = false;
        interact();
        // Later, so a click that opens a list (and pins) as the button comes
        // up keeps the shade.
        if (releasePending)
            Qt.callLater(state.endGrace);
    }

    function endGrace() {
        if (!releasePending || pointerDown)
            return;
        releasePending = false;
        if (!pinned)
            hide();
    }

    readonly property Timer holdTimer: Timer {
        interval: state.holdDelay
        onTriggered: state.show()
    }

    readonly property Timer safetyTimer: Timer {
        interval: state.maxVisible
        running: state.shown && !state.pinned
        onTriggered: state.hide()
    }
}

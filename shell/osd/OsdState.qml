// When the volume and brightness pill is up (#251). Osd.qml feeds it the
// `show` IPC call the hardware key binds make after changing the level
// (nix/hm/keymap.nix), and whether the overlay is open. It is plain QtQuick so
// the tests can drive it offscreen (nix/tests/osd.qml).
//
// Each call shows the pill for `hold` ms from that call, so a held key (the
// binds repeat) keeps it up and it goes `hold` after the last one. Another
// kind swaps the content in place. While the overlay is open nothing shows:
// its tiles already show the level, and the pill would sit over the shade.
import QtQuick

QtObject {
    id: state

    // What the pill shows: "volume", "brightness", "mic", "power" (the
    // charging pill, #244), "focus" (focus mode starting or ending, #248)
    // "night" (night light turning on or off, #252) or "saver" (power
    // saver at low battery, and the profile back, #412) or "sounds"
    // (strata's own sound level, #425) or "display" (a monitor plugged in
    // or unplugged, #439) or "layout" (the keyboard layout switched,
    // #439) or "unplug" (media paused as its output went away, #567);
    // empty before the first call.
    property string kind: ""
    property bool shown: false
    // The overlay is open: hide, and ignore calls until it closes.
    property bool suppressed: false
    property int hold: 1200
    // The charging, power saver and display pills stay longer: nothing the
    // user pressed caused them.
    property int powerHold: 2000
    property int focusHold: 1500

    // Just before `shown` turns true, so the host can pick the screen.
    signal showing

    // A key changed `k`'s level. False for an unknown kind.
    function show(k) {
        if (k !== "volume" && k !== "sounds" && k !== "brightness" && k !== "mic" && k !== "power" && k !== "focus" && k !== "night" && k !== "saver" && k !== "display" && k !== "layout" && k !== "unplug")
            return false;
        if (suppressed)
            return true;
        kind = k;
        if (!shown) {
            showing();
            shown = true;
        }
        holdTimer.interval = k === "power" || k === "saver" || k === "display" || k === "unplug" ? powerHold : k === "focus" || k === "night" || k === "layout" ? focusHold : hold;
        holdTimer.restart();
        return true;
    }

    function hide() {
        holdTimer.stop();
        shown = false;
    }

    onSuppressedChanged: {
        if (suppressed)
            hide();
    }

    readonly property Timer holdTimer: Timer {
        onTriggered: state.shown = false
    }
}

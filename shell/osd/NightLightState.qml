// When the night light pill shows, and what it says (#252): night light
// turning on or off, however it happened (the shade's tile, the palette,
// the schedule at sunset). Osd.qml feeds it strata-core's `nightLight`
// part and shows the pill on `changed`; it is plain QtQuick so the tests
// can drive it offscreen (nix/tests/osd.qml).
//
// Watched rather than asked for, as the focus pill is (#248): the part says
// what changed, whoever changed it. The first part after the shell starts
// or strata-core comes back shows nothing, so a restart or a login pops no
// pill. Only `on` turning counts; a new `next` alone (a hold ending into
// the schedule, a new day's sunset) shows nothing. A part while hyprsunset
// is down (strata-core's first, before it has asked) is passed over: the
// screen is not tinted then, so the pill shows if hyprsunset comes back
// with the tint changed, which is when the screen changes.
import QtQuick
import ".."
import "../nightlight.js" as NightLight

QtObject {
    id: state

    // strata-core's `nightLight` part, or null while it is down.
    property var part: null
    // The time the detail is worded from (ms); the tests set it.
    property var now: null

    // Whether night light is on, as last seen; null before the first part.
    property var seen: null

    // Something to show.
    signal changed

    readonly property bool on: seen === true
    // "Night light on", "Night light off".
    readonly property string word: NightLight.word(on)
    // "off at 06:48", "on tomorrow at 16:32", or "".
    property string detail: ""

    function update() {
        if (!part) {
            seen = null;
            return;
        }
        if (part.available !== true)
            return;
        const was = seen;
        const isOn = part.on === true;
        seen = isOn;
        if (was === null || was === isOn)
            return;
        detail = NightLight.next(part, state.now ?? Date.now(), Theme);
        changed();
    }

    onPartChanged: update()
}

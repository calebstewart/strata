// When the keyboard layout pill shows, and what it says (#439): the
// layout switched, however it was (the palette, the shade's tile, xkb's
// own grp: toggle, `hyprctl switchxkblayout`). Osd.qml feeds it
// strata-core's `keyboard` part and shows the pill on `changed`; it is
// plain QtQuick so the tests can drive it offscreen (nix/tests/osd.qml).
//
// Only with more than one layout. The first part after the shell starts or
// strata-core comes back shows nothing.
import QtQuick
import "../display.js" as Display

QtObject {
    id: state

    // strata-core's `keyboard` part, or null while it is down.
    property var part: null

    // The active layout's index, as last seen; -1 before the first.
    property int seen: -1

    // "German", and "de · 2 of 2".
    property string word: ""
    property string detail: ""

    // Something to show.
    signal changed

    function update() {
        const layouts = part?.layouts ?? [];
        if (layouts.length < 2) {
            seen = -1;
            return;
        }
        const active = part.active ?? 0;
        const was = seen;
        seen = active;
        if (was < 0 || was === active)
            return;
        const l = layouts[active];
        word = Display.activeLayout(part);
        detail = (l ? l.code : "") + " · " + (active + 1) + " of " + layouts.length;
        changed();
    }

    onPartChanged: update()
}

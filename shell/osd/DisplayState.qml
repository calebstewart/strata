// When the display pill shows, and what it says (#439): a monitor plugged
// in ("EB-W49", "extended right · 1920×1080 · scale 1") or unplugged.
// Osd.qml feeds it strata-core's `display` part and shows the pill on
// `changed`; it is plain QtQuick so the tests can drive it offscreen
// (nix/tests/osd.qml).
//
// Watched rather than asked for, as the charging pill is: nothing strata
// does causes it. The first part after the shell starts or strata-core
// comes back shows nothing, so a restart or a login pops no pill. A
// monitor is told apart by its connector and its description, so a
// screen swapped on the same port counts as one out and one in. A monitor
// turned off is still plugged in: it shows nothing.
import QtQuick
import "../display.js" as Display

QtObject {
    id: state

    // strata-core's `display` part, or null while it is down.
    property var part: null

    // Each monitor seen, by connector and description; null before the
    // first part.
    property var seen: null

    // The pill's word (the monitor's name) and detail.
    property string word: ""
    property string detail: ""
    // Whether the last change was a monitor plugged in.
    property bool plugged: true

    // Something to show.
    signal changed

    function key(m) {
        return m.name + "\n" + (m.description ?? "");
    }

    function update() {
        if (!part || part.available !== true) {
            seen = null;
            return;
        }
        const monitors = part.monitors ?? [];
        const now = {};
        for (const m of monitors)
            now[key(m)] = m;
        const was = seen;
        seen = now;
        if (was === null)
            return;
        let added = null, removed = null;
        for (const k in now)
            if (!(k in was))
                added = now[k];
        for (const k in was)
            if (!(k in now))
                removed = was[k];
        if (added) {
            word = Display.monitorName(added);
            detail = Display.placement(added, monitors);
            plugged = true;
            changed();
        } else if (removed) {
            word = Display.monitorName(removed);
            detail = "unplugged";
            plugged = false;
            changed();
        }
    }

    onPartChanged: update()
}

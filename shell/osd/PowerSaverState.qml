// When the power saver pill shows, and what it says (#412): strata-core
// switched to power saver at low battery, or put the profile before it
// back on plugging in or once the charge recovered. Osd.qml feeds it
// strata-core's `power` part and shows the pill on `changed`; it is plain
// QtQuick so the tests can drive it offscreen (nix/tests/osd.qml).
//
// The part's `autoSaver` is the last thing strata-core did, numbered by
// `seq`; a new number is something to show. A profile picked by hand is
// not in it, so the user's own choice pops no pill here. The first part
// after the shell starts or strata-core comes back shows nothing, so a
// restart or a login pops no pill.
import QtQuick
import "../power.js" as Power

QtObject {
    id: state

    // strata-core's `power` part, or null while it is down.
    property var part: null

    // The last event's number; null before the first part.
    property var seen: null
    // The event shown: { event, profile, reason, percent }.
    property var shown: null

    // Something to show.
    signal changed

    // Power saver on (else a profile restored).
    readonly property bool on: shown?.event === "on"
    // "Power saver on", or the profile restored: "Balanced".
    readonly property string word: on ? "Power saver on" : Power.profileTitle(shown?.profile ?? "")
    // "battery at 20%", "plugged in".
    readonly property string detail: {
        const e = shown;
        if (!e)
            return "";
        return e.reason === "plugged" ? "plugged in" : "battery at " + e.percent + "%";
    }
    // The profile's glyph, as the Power mode tile has it.
    readonly property string glyph: Power.profileGlyph(on ? "power-saver" : shown?.profile ?? "")

    function update() {
        if (!part) {
            seen = null;
            return;
        }
        const e = part.autoSaver ?? null;
        const seq = e ? e.seq : 0;
        const was = seen;
        seen = seq;
        if (was === null || was === seq || !e)
            return;
        shown = e;
        changed();
    }

    onPartChanged: update()
}

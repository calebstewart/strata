// When the unplug pill shows, and what it says (#567): strata-core paused
// the players because the output they played on went away (headphones
// pulled out, a headset switched off). Osd.qml feeds it strata-core's
// `media` part and shows the pill on `changed`; it is plain QtQuick so the
// tests can drive it offscreen (nix/tests/osd.qml).
//
// The part's `unplugPaused` is the last pause, numbered by `seq`; a new
// number is something to show. strata-core sets it only when it paused
// something. The first part after the shell starts or strata-core comes
// back shows nothing, so a restart pops no pill.
import QtQuick

QtObject {
    id: state

    // strata-core's `media` part, or null while it is down.
    property var part: null

    // The last pause's number; null before the first part.
    property var seen: null
    // The pause shown: { seq, device, reason, players }.
    property var shown: null

    // Something to show.
    signal changed

    readonly property string word: "Paused"
    // "Headphones unplugged", "WH-1000XM4 disconnected".
    readonly property string detail: shown ? (shown.device ?? "") + " " + (shown.reason === "disconnected" ? "disconnected" : "unplugged") : ""

    function update() {
        if (!part) {
            seen = null;
            return;
        }
        const e = part.unplugPaused ?? null;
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
